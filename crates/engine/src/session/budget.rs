//! The session's memory budget: its limits, the ledger's measurement and enforcement, the
//! host's cache allowance and job checks.

use std::sync::{Arc, Weak};

use fantasymapcraft_doc::Map;

use super::{Phase, Session};
use crate::error::ToolError;
use crate::history::{DropReason, Dropped};
use crate::memory::{self, Accounts, MemoryLimits, MemoryReport};

impl Session {
    /// Sets the memory limits (see [`Session::with_memory_limits`]); they apply from the next
    /// measurement and [`Session::work`] call.
    pub fn set_memory_limits(&mut self, limits: MemoryLimits) -> Result<(), ToolError> {
        limits.validate()?;
        self.pending.blocked = None;
        self.limits = limits;
        Ok(())
    }

    /// The memory limits.
    pub fn memory_limits(&self) -> MemoryLimits {
        self.limits
    }

    /// What the session holds, as last measured (after the last commit or
    /// [`Session::measure_memory`]): an underestimate unless [`Session::memory_known`].
    pub fn memory(&self) -> Accounts {
        self.accounts
    }

    /// Whether the last measurement completed within its limit and nothing the session holds
    /// changed since (an admission, a withdrawal, a published result, a commit or a pin makes it
    /// stale; a job dropping its pin is not seen, and only lowers what is held).
    pub fn memory_known(&self) -> bool {
        self.measured
    }

    /// Measures what the session holds now and enforces the limits: history steps are dropped,
    /// oldest first, as [`crate::memory`] says; each is in the report.
    pub fn measure_memory(&mut self) -> MemoryReport {
        self.in_phase(Phase::Measure, Session::enforce_memory)
    }

    /// Records what the host's caches hold (`derive`'s `Cache::bytes`), for the ledger. Caches
    /// are evicted before anything else, by the host: see [`Session::cache_allowance`].
    pub fn set_cache_bytes(&mut self, bytes: u64) {
        self.accounts.caches = bytes;
    }

    /// Records what the GPU's textures hold ([`Accounts::surfaces`]): never evicted, so the caches
    /// give way at once ([`Session::cache_allowance`] shrinks by it), and the scheduler's looks and
    /// then history from the next measurement or [`Session::work`] call.
    pub fn set_surface_bytes(&mut self, bytes: u64) {
        if self.accounts.surfaces != bytes {
            self.pending.blocked = None;
        }
        self.accounts.surfaces = bytes;
    }

    /// The most the GPU's surfaces may hold within the budget, beside everything else the session
    /// holds now but the caches (which give way to them): measured afresh, as for
    /// [`Session::cache_allowance`]; 0 when the measurement does not complete. The host sizes its
    /// atlas slots and the compositor's surface budget from it. It may be less than
    /// [`Accounts::surfaces`] (the surfaces are past it by the difference), so the room left for
    /// them to grow is `surface_allowance().saturating_sub(memory().surfaces)`.
    pub fn surface_allowance(&mut self) -> u64 {
        self.in_phase(Phase::Measure, |s| s.measure(false));
        if self.measured { self.limits.budget.saturating_sub(self.accounts.beside_surfaces()) } else { 0 }
    }

    /// The most the host's caches may hold within the budget, beside everything else the session
    /// holds now: measured afresh (dropping nothing), since pending views and pins change between
    /// commits; 0 when the measurement does not complete (an underestimate grants nothing).
    pub fn cache_allowance(&mut self) -> u64 {
        self.in_phase(Phase::Measure, |s| s.measure(false));
        if self.measured { self.limits.budget.saturating_sub(self.accounts.held()) } else { 0 }
    }

    /// Measures what the session holds now (dropping nothing) and refuses a new job needing
    /// `bytes`: with [`ToolError::MemoryUnknown`] when the measurement did not complete, with
    /// [`ToolError::OverBudget`] when the job would take the session past its budget with every
    /// cache evicted (§3.3: the last resort, after caches and history).
    pub fn check_job(&mut self, bytes: u64) -> Result<(), ToolError> {
        if !self.in_phase(Phase::Measure, |s| s.measure(false)).complete {
            return Err(ToolError::MemoryUnknown);
        }
        if self.accounts.held().saturating_add(bytes) > self.limits.budget {
            Err(ToolError::OverBudget { needed: bytes, budget: self.limits.budget })
        } else {
            Ok(())
        }
    }

    /// The bytes the budget leaves free beside what the session holds now, for what a query draws to answer.
    pub(crate) fn room_to_draw(&mut self) -> Result<u64, ToolError> {
        self.check_job(0)?;
        Ok(self.limits.budget.saturating_sub(self.accounts.held()))
    }

    /// Use the ledger's eviction order for an already charged bundle reservation.
    /// A refused admission (incomplete or impossible measurement) drops nothing; step and
    /// history caps apply at the next ordinary measurement.
    pub(super) fn admit_bundle_memory(&mut self) -> MemoryReport {
        let report = self.measure(false);
        if !report.complete {
            return report;
        }
        // Measure the hypothetical state after all evictable holdings are gone. Shared nodes
        // retained by pending work still count, even if a look or history also holds them now.
        let pinned: Vec<_> = self.pins.iter().filter_map(Weak::upgrade).collect();
        let mandatory = self.mandatory_held();
        let remaining = memory::measure(
            self.committed.as_ref(),
            self.pending.iter().flat_map(|p| p.result.map.iter().chain(p.prepared.as_ref().and_then(|x| x.staged.map.as_ref()))),
            pinned.iter().filter_map(|h| h.as_ref().as_ref()),
            &[],
            &mandatory.addresses(),
            self.limits.max_visits,
        );
        let needed = remaining
            .accounts
            .committed
            .saturating_add(remaining.accounts.speculative)
            .saturating_add(remaining.accounts.pinned)
            .saturating_add(remaining.accounts.derived)
            .saturating_add(mandatory.owned)
            .saturating_add(self.accounts.reserved)
            .saturating_add(self.accounts.packs)
            .saturating_add(self.accounts.surfaces);
        if !remaining.complete || needed > self.limits.budget {
            return report;
        }
        self.evict_derived();
        let enforced = self.enforce_memory();
        let mut report = self.measure(false);
        report.dropped = enforced.dropped;
        // Ordinary enforcement leaves room for evictable derived holdings. During admission,
        // mandatory derived holdings must fit too; remeasure after each drop because shared
        // nodes can move from history's account to the mandatory holders' account.
        // An incomplete remeasure stops the drops: its count is not a basis for dropping more.
        while report.complete && report.accounts.held() > self.limits.budget {
            let Some(step) = self.history.drop_first() else { break };
            let before = report.accounts.held();
            let next = self.measure(false);
            report.dropped.push(Dropped {
                name: step.name,
                command: step.command,
                bytes: before.saturating_sub(next.accounts.held()),
                reason: DropReason::Budget,
            });
            report.accounts = next.accounts;
            report.complete = next.complete;
        }
        report
    }

    /// The ledger's measurement and enforcement (see [`crate::memory`]).
    pub(super) fn enforce_memory(&mut self) -> MemoryReport {
        self.measure(true)
    }

    /// Measures what the session holds; with `enforce`, drops history steps to keep within the
    /// limits (each in the report, for the caller to announce).
    fn measure(&mut self, enforce: bool) -> MemoryReport {
        let mut dropped = Vec::new();
        while enforce && self.history.len() > self.limits.max_steps {
            let Some(s) = self.history.drop_first() else { break };
            dropped.push(Dropped { name: s.name, command: s.command, bytes: 0, reason: DropReason::Steps });
        }
        self.pins.retain(|w| w.strong_count() > 0);
        let pinned: Vec<Arc<Option<Map>>> = self.pins.iter().filter_map(Weak::upgrade).collect();
        // Each pending view, and the map a transaction held in `Committing` (or in doubt) will
        // write: its own when its ids were re-keyed, sharing what it did not change.
        let views = self.pending.iter().flat_map(|p| p.result.map.iter().chain(p.prepared.as_ref().and_then(|x| x.staged.map.as_ref())));
        let held = self.scheduler_held();
        let m = memory::measure_incremental(
            self.committed.as_ref(),
            views,
            pinned.iter().filter_map(|h| h.as_ref().as_ref()),
            self.history.ledger(),
            held.shared().map(|(addr, bytes, _)| (addr, bytes)),
            self.limits.max_visits,
        );
        self.reservations.retain(|w| w.strong_count() > 0);
        // Beside the jobs' reservations, the seals waiting for the disk with writes apart.
        let reserved = self.reservations.iter().filter_map(Weak::upgrade).fold(self.backlog_bytes(), |t, r| t.saturating_add(r.0));
        // The scheduler: what it owns alone, and its shared allocations past the maps' (counted
        // once, by the walk).
        let mut accounts = Accounts {
            caches: self.accounts.caches,
            surfaces: self.accounts.surfaces,
            reserved,
            // With what the batches out reserved (#328 PR 3a): their working memory, which the
            // host's allowances leave room for as they leave it for what the scheduler holds.
            derived: held.owned.saturating_add(m.accounts.derived).saturating_add(self.work.reserved_out()),
            packs: self.packs_held(),
            ..m.accounts
        };
        if enforce && m.complete {
            // Caches are evicted first (by the host), so history may keep what the budget leaves
            // with none beside what is never evicted, within its own cap.
            let allowed = self.limits.history_cap.min(self.limits.budget.saturating_sub(accounts.fixed()));
            while accounts.history > allowed {
                let reason = if accounts.history > self.limits.history_cap { DropReason::HistoryCap } else { DropReason::Budget };
                let Some((s, bytes)) = self.history.drop_first_beyond(&m.foreground) else { break };
                accounts.history = accounts.history.saturating_sub(bytes);
                dropped.push(Dropped { name: s.name, command: s.command, bytes, reason });
            }
        }
        self.accounts = accounts;
        // The scheduler's looks give way to history: evicted to what the budget leaves after it
        // (counted then by their upper count until the next measurement).
        if enforce && m.complete && accounts.derived > self.derived_allowance() {
            self.evict_derived();
        }
        let accounts = self.accounts;
        self.measured = m.complete;
        MemoryReport { accounts, complete: m.complete, dropped }
    }

    #[cfg(test)]
    fn measure_full_walk(&self) -> (Accounts, Vec<u64>, bool) {
        let pinned: Vec<Arc<Option<Map>>> = self.pins.iter().filter_map(Weak::upgrade).collect();
        let steps: Vec<&crate::history::Step> = self.history.in_drop_order().collect();
        let views = self.pending.iter().flat_map(|p| p.result.map.iter().chain(p.prepared.as_ref().and_then(|x| x.staged.map.as_ref())));
        let held = self.scheduler_held();
        let m = memory::measure(
            self.committed.as_ref(),
            views,
            pinned.iter().filter_map(|h| h.as_ref().as_ref()),
            &steps,
            &held.addresses(),
            self.limits.max_visits,
        );
        let reserved = self.reservations.iter().filter_map(Weak::upgrade).fold(0u64, |t, r| t.saturating_add(r.0));
        let accounts = Accounts {
            caches: self.accounts.caches,
            surfaces: self.accounts.surfaces,
            reserved,
            derived: held.owned.saturating_add(m.accounts.derived),
            packs: self.packs_held(),
            ..m.accounts
        };
        (accounts, m.steps, m.complete)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use fantasymapcraft_base::{ObjectId, Parallel};
    use fantasymapcraft_derive::{CancelToken, NoProgress};
    use fantasymapcraft_doc::{MapKind, Payload, memory::Visit};
    use serde_json::{Value, json};

    use super::*;
    use crate::{Admission, Authority, Call, Caller, Keys, Pinned, Registry, WorkBudget};

    struct InOrder;
    impl Parallel for InOrder {
        fn for_each_index(&self, n: usize, job: &(dyn Fn(usize) + Sync)) {
            for i in 0..n {
                job(i);
            }
        }
    }

    fn invoke(r: &Registry, s: &mut Session, name: &str, params: Value) -> Result<Value, crate::Refusal> {
        r.invoke(s, name, params, &Authority::without_files(Caller::Cli), &CancelToken::new(), &NoProgress).map(|o| o.value)
    }

    fn admit_ui(r: &Registry, s: &mut Session, name: &str, params: Value) -> Result<fantasymapcraft_base::TxId, crate::Refusal> {
        let authority = Authority::without_files(Caller::Ui);
        let cancel = CancelToken::new();
        let call = Call { invocation: None, authority: &authority, cancel: &cancel, progress: &NoProgress };
        match r.admit(s, name, params, &call)? {
            Admission::Pending { admitted, .. } => Ok(admitted.tx),
            Admission::Done(_) => panic!("expected pending admission for {name}"),
        }
    }

    fn walk_history_nodes(s: &Session) -> (BTreeMap<usize, u64>, u128) {
        let mut nodes = BTreeMap::new();
        let mut total = 0u128;
        for step in s.history.in_drop_order() {
            for map in [&step.after, &step.before] {
                let _ = map.visit_nodes(&mut |n| {
                    if let std::collections::btree_map::Entry::Vacant(e) = nodes.entry(n.addr) {
                        let b = n.bytes();
                        e.insert(b);
                        total = total.saturating_add(u128::from(b));
                        Visit::Descend
                    } else {
                        Visit::Skip
                    }
                });
            }
        }
        (nodes, total)
    }

    fn assert_matches_full_walk(s: &mut Session, check_all_drops: bool, label: &str) {
        // 1. HistoryLedger node set and exact total_bytes match a fresh walk over History alone.
        let (expected_nodes, expected_total) = walk_history_nodes(s);
        assert_eq!(s.history.ledger().node_bytes(), expected_nodes, "{label}: HistoryLedger node set drifted");
        assert_eq!(s.history.ledger().total_bytes(), expected_total, "{label}: HistoryLedger total_bytes drifted");

        // 2. Non-enforcing incremental measure matches the full walk on every account.
        let (walk_accounts, walk_steps, walk_complete) = s.measure_full_walk();
        let inc = s.measure(false);
        assert!(walk_complete, "{label}: test walk should complete within max_visits");
        assert_eq!(inc.complete, walk_complete, "{label}: completeness mismatch");
        assert_eq!(inc.accounts, walk_accounts, "{label}: accounts mismatch");

        // 3. Optionally verify that dropping every step in drop order reports the exact per-step
        //    charges from the full walk and drains the ledger to zero.
        if check_all_drops && !s.history.is_empty() {
            let mut cloned = s.clone();
            let lim = cloned.memory_limits();
            cloned.set_memory_limits(MemoryLimits { history_cap: 0, ..lim }).unwrap();
            let report = cloned.measure_memory();
            assert!(report.complete, "{label}: drop-all check should complete");
            let expected_commands: Vec<_> = s.history.in_drop_order().map(|st| st.command).collect();
            let mut remaining = walk_accounts.history;
            let mut expected_drops = Vec::new();
            for (cmd, bytes) in expected_commands.into_iter().zip(walk_steps) {
                if remaining == 0 {
                    break;
                }
                remaining = remaining.saturating_sub(bytes);
                expected_drops.push((cmd, bytes));
            }
            let actual_drops: Vec<_> = report.dropped.iter().map(|d| (d.command, d.bytes)).collect();
            assert_eq!(actual_drops, expected_drops, "{label}: per-step drop bytes mismatch");
            assert_eq!(report.accounts.history, 0, "{label}: history after dropping all");
            // Drop any remaining zero-byte steps (fully shadowed by foreground) and check empty.
            while cloned.history.drop_first().is_some() {}
            assert!(cloned.history.ledger().node_bytes().is_empty(), "{label}: ledger not empty after dropping all steps");
            assert_eq!(cloned.history.ledger().total_bytes(), 0, "{label}: total_bytes not zero after dropping all steps");
        }
    }

    fn stroke_params(target: Option<ObjectId>, x: f64, y: f64, mode: &str) -> Value {
        let mut params = json!({
            "brush": {"id": "land-rough", "version": 1},
            "mode": mode,
            "input": {"device": "mouse", "samples": [
                {"t_ms": 0.0, "x": x, "y": y, "scale": 0.5},
                {"t_ms": 8.0, "x": x + 60.0, "y": y + 10.0, "scale": 0.5}
            ]}
        });
        if let Some(id) = target {
            params["target"] = json!(id.raw());
        } else {
            params["new"] = json!({"kind": "region", "core": "world.land"});
        }
        params
    }

    fn fresh_world(r: &Registry) -> (Session, [ObjectId; 2]) {
        let mut s = Session::new().with_look(crate::looks::development(MapKind::World).unwrap()).with_packs([crate::looks::development_pack().unwrap()]);
        invoke(r, &mut s, "map.new", json!({"kind": "world"})).unwrap();
        let o0 =
            ObjectId::from_raw(invoke(r, &mut s, "brush.stroke", stroke_params(None, 0.0, 0.0, "add")).unwrap()["ids"]["object"].as_u64().unwrap()).unwrap();
        let o1 =
            ObjectId::from_raw(invoke(r, &mut s, "brush.stroke", stroke_params(None, 300.0, 0.0, "add")).unwrap()["ids"]["object"].as_u64().unwrap()).unwrap();
        (s, [o0, o1])
    }

    #[test]
    fn incremental_ledger_equals_full_walk_across_random_history_lifecycles() {
        let r = Registry::with_all_tools().unwrap();
        let mut actions_seen = [0usize; 14];
        let (mut undos, mut redos, mut redo_clears, mut deep_edits, mut cap_drops, mut budget_drops, mut step_drops, mut non_empty_clears) =
            (0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
        for seed in 1..=6u64 {
            let mut rng = 0x4970_0000_u64 ^ (seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut next = || -> usize {
                rng ^= rng << 13;
                rng ^= rng >> 7;
                rng ^= rng << 17;
                rng as usize
            };
            let (mut s, mut objs) = fresh_world(&r);
            let mut pins: Vec<Pinned> = Vec::new();
            assert_matches_full_walk(&mut s, true, &format!("seed {seed} init"));

            for step_i in 0..90 {
                let action = next() % 14;
                actions_seen[action] += 1;
                let label = format!("seed {seed} op {step_i} action {action}");
                match action {
                    0 | 1 => {
                        // Paint onto one of two shared painted objects (shares entries & outline chunks).
                        let had_redo = s.history.redo_steps().next().is_some();
                        let target = objs[action].take_if_present(&s);
                        let x = if action == 0 { (next() % 50) as f64 } else { 300.0 + (next() % 50) as f64 };
                        let y = (next() % 40) as f64;
                        let mode = if next().is_multiple_of(3) { "remove" } else { "add" };
                        if let Ok(v) = invoke(&r, &mut s, "brush.stroke", stroke_params(target, x, y, mode)) {
                            if had_redo && s.history.redo_steps().next().is_none() {
                                redo_clears += 1;
                            }
                            if target.is_none()
                                && let Some(raw) = v["ids"]["object"].as_u64().and_then(ObjectId::from_raw)
                            {
                                objs[action] = raw;
                            }
                        }
                    }
                    2 => {
                        // Add a separate polygon fill object.
                        let x = 600.0 + (next() % 80) as f64;
                        let y = (next() % 80) as f64;
                        let _ = invoke(&r, &mut s, "land.fill_polygon", json!({ "rings": [[[x, y], [x + 30.0, y], [x + 15.0, y + 30.0]]] }));
                    }
                    3 => {
                        // Deep edit (reshape or delete an earlier stroke entry) when entries exist.
                        let target = objs[next() % 2];
                        if let Some(obj) = s.map().and_then(|m| m.object(target))
                            && let Payload::Painted { painted, .. } = obj.payload()
                            && !painted.entries.is_empty()
                        {
                            let idx = next() % painted.entries.len();
                            let entry_id = painted.entries[idx].id().raw();
                            let res = if next().is_multiple_of(2) {
                                invoke(&r, &mut s, "stroke.reshape", json!({ "object": target.raw(), "stroke": entry_id, "offset": [2.0, -1.0] }))
                            } else {
                                invoke(&r, &mut s, "stroke.delete", json!({ "object": target.raw(), "stroke": entry_id }))
                            };
                            if res.is_ok() {
                                deep_edits += 1;
                            }
                        }
                    }
                    4 => {
                        // Layer edit (changes layers while sharing every object and outline).
                        let _ = invoke(&r, &mut s, "layer.add", json!({ "core": "world.land", "name": format!("L{step_i}") }));
                    }
                    5 | 6 => {
                        // Undo (moves step from undo to redo, shifting shared objects).
                        if invoke(&r, &mut s, "history.undo", json!({})).is_ok() {
                            undos += 1;
                        }
                    }
                    7 => {
                        // Redo (moves step back from redo to undo).
                        if invoke(&r, &mut s, "history.redo", json!({})).is_ok() {
                            redos += 1;
                        }
                    }
                    8 => {
                        // Admit a pending view without committing, check agreement, then either withdraw or settle.
                        let _ = admit_ui(&r, &mut s, "layer.add", json!({ "core": "world.water", "name": format!("P{step_i}") }));
                        assert_matches_full_walk(&mut s, false, &format!("{label} while pending"));
                        if next().is_multiple_of(2) {
                            if let Some(tx) = s.pending.back().map(|p| p.input.tx) {
                                let _ = s.withdraw(tx);
                            }
                        } else {
                            let _ = s.settle();
                        }
                    }
                    9 => {
                        // Hold or release a pinned snapshot overlapping with History.
                        if pins.len() < 2 && next().is_multiple_of(2) {
                            pins.push(s.pin(Keys::whole_map()));
                        } else if !pins.is_empty() {
                            pins.remove(0);
                        }
                    }
                    10 => {
                        // Request derived looks so scheduler shares nodes with committed and History.
                        if let Some(m) = s.map() {
                            let ids: Vec<ObjectId> = m.objects().iter().map(|o| o.id()).collect();
                            s.request_looks(ids);
                            let _ = s.work(&InOrder, WorkBudget::default());
                        }
                    }
                    11 => {
                        // Cap drop (by max_steps, history_cap, or budget) checked against full walk.
                        if s.history.len() >= 2 {
                            let normal = s.memory_limits();
                            let (before_accounts, before_steps, _) = s.measure_full_walk();
                            let before_cmds: Vec<_> = s.history.in_drop_order().map(|st| st.command).collect();
                            match next() % 3 {
                                0 => {
                                    // max_steps cap
                                    let keep = (s.history.len() / 2).max(1);
                                    s.set_memory_limits(MemoryLimits { max_steps: keep, ..normal }).unwrap();
                                    let report = s.measure_memory();
                                    assert_eq!(report.dropped.len(), before_cmds.len() - keep, "{label} max_steps");
                                    step_drops += report.dropped.len();
                                }
                                1 if before_accounts.history > 0 => {
                                    // history_cap drop
                                    let cap = before_accounts.history / 2;
                                    s.set_memory_limits(MemoryLimits { history_cap: cap, ..normal }).unwrap();
                                    let report = s.measure_memory();
                                    let mut rem = before_accounts.history;
                                    let mut want = Vec::new();
                                    for (cmd, bytes) in before_cmds.into_iter().zip(before_steps) {
                                        if rem <= cap {
                                            break;
                                        }
                                        rem = rem.saturating_sub(bytes);
                                        want.push((cmd, bytes, DropReason::HistoryCap));
                                    }
                                    let got: Vec<_> = report.dropped.iter().map(|d| (d.command, d.bytes, d.reason)).collect();
                                    assert_eq!(got, want, "{label} history_cap");
                                    cap_drops += report.dropped.len();
                                }
                                _ if before_accounts.history > 0 => {
                                    // budget drop (via tight budget beside fixed accounts)
                                    let fixed = before_accounts.fixed();
                                    let allow = before_accounts.history / 2;
                                    let budget = fixed.saturating_add(allow);
                                    let history_cap = budget;
                                    s.set_memory_limits(MemoryLimits { budget, history_cap, ..normal }).unwrap();
                                    let report = s.measure_memory();
                                    let mut rem = before_accounts.history;
                                    let mut want = Vec::new();
                                    for (cmd, bytes) in before_cmds.into_iter().zip(before_steps) {
                                        if rem <= allow {
                                            break;
                                        }
                                        let reason = if rem > history_cap { DropReason::HistoryCap } else { DropReason::Budget };
                                        rem = rem.saturating_sub(bytes);
                                        want.push((cmd, bytes, reason));
                                    }
                                    let got: Vec<_> = report.dropped.iter().map(|d| (d.command, d.bytes, d.reason)).collect();
                                    assert_eq!(got, want, "{label} budget");
                                    budget_drops += report.dropped.len();
                                }
                                _ => {}
                            }
                            s.set_memory_limits(normal).unwrap();
                        }
                    }
                    12 => {
                        // Clone the session (independent HistoryLedger).
                        s = s.clone();
                    }
                    _ => {
                        // Clear History directly (testing `History::clear()` while committed/pins/looks
                        // remain alive), verify agreement, then start a fresh map.
                        if !s.history.is_empty() {
                            non_empty_clears += 1;
                        }
                        s.history.clear();
                        assert!(s.history.is_empty());
                        assert!(s.history.ledger().node_bytes().is_empty());
                        assert_eq!(s.history.ledger().total_bytes(), 0);
                        assert_matches_full_walk(&mut s, false, &format!("{label} after clear"));
                        let (fresh, new_objs) = fresh_world(&r);
                        s = fresh;
                        objs = new_objs;
                        pins.clear();
                    }
                }
                assert_matches_full_walk(&mut s, step_i % 15 == 0, &label);
            }
        }
        assert!(actions_seen.into_iter().all(|c| c > 0), "every action must run: {actions_seen:?}");
        assert!(
            undos > 0 && redos > 0 && redo_clears > 0 && deep_edits > 0 && cap_drops > 0 && budget_drops > 0 && step_drops > 0 && non_empty_clears > 0,
            "all history transitions must occur: undos={undos} redos={redos} redo_clears={redo_clears} deep_edits={deep_edits} cap_drops={cap_drops} budget_drops={budget_drops} step_drops={step_drops} clears={non_empty_clears}"
        );
    }

    #[test]
    fn incremental_measurement_does_not_walk_history() {
        let r = Registry::with_all_tools().unwrap();
        let (mut s, [o0, _]) = fresh_world(&r);
        for i in 0..25 {
            invoke(&r, &mut s, "brush.stroke", stroke_params(Some(o0), (i as f64) * 3.0, 0.0, "add")).unwrap();
        }
        // Count the visits of the committed map and scheduler shared allocations alone.
        let mut foreground_visits = s.scheduler_held().shared().count() as u64;
        let mut seen = std::collections::BTreeSet::new();
        let _ = s.committed.as_ref().unwrap().visit_nodes(&mut |n| {
            let fresh = seen.insert(n.addr);
            foreground_visits += if fresh { n.cost.max(1) } else { 1 };
            if fresh { Visit::Descend } else { Visit::Skip }
        });
        let (unbounded_accounts, _, unbounded_complete) = s.measure_full_walk();
        assert!(unbounded_complete);

        // With max_visits equal to the foreground + scheduler visits, a full walk over all 27 steps
        // cannot complete, whereas the incremental ledger completes and reports the exact totals
        // both before and after undo.
        let tight = MemoryLimits { max_visits: foreground_visits, ..s.memory_limits() };
        s.set_memory_limits(tight).unwrap();
        let (_, _, walk_complete) = s.measure_full_walk();
        assert!(!walk_complete, "the full walk must exceed the foreground visit budget across 27 history steps");
        let report = s.measure_memory();
        assert!(report.complete, "the incremental ledger must complete within the foreground visit budget");
        assert_eq!(report.accounts, unbounded_accounts);

        // Undo moves a step to redo without changing History's node set; the foreground is smaller
        // or equal in visits, so measuring still completes and agrees with an unbounded full walk.
        let normal = MemoryLimits::default();
        s.set_memory_limits(normal).unwrap();
        invoke(&r, &mut s, "history.undo", json!({})).unwrap();
        let (after_undo_accounts, _, after_undo_complete) = s.measure_full_walk();
        assert!(after_undo_complete);
        s.set_memory_limits(tight).unwrap();
        assert!(!s.measure_full_walk().2);
        let after_undo = s.measure_memory();
        assert!(after_undo.complete);
        assert_eq!(after_undo.accounts, after_undo_accounts);
    }

    trait Present {
        fn take_if_present(self, s: &Session) -> Option<ObjectId>;
    }

    impl Present for ObjectId {
        fn take_if_present(self, s: &Session) -> Option<ObjectId> {
            s.map().and_then(|m| m.object(self)).map(|_| self)
        }
    }

    /// #344, #1002: what a host works out for itself is in the ledger, memory and map, until the last hold on it goes, whatever
    /// became of the map meanwhile; and it is refused where it does not fit beside the host's caches, which are not asked to go.
    #[test]
    fn a_hosts_own_work_is_counted_until_it_ends_and_refused_past_the_budget() {
        let r = Registry::with_all_tools().unwrap();
        let mut s = Session::new();
        invoke(&r, &mut s, "map.new", json!({"kind": "world"})).unwrap();
        invoke(&r, &mut s, "land.fill_polygon", json!({"rings": [[[-300, -300], [300, -300], [0, 300]]]})).unwrap();
        let before = s.cache_allowance();
        let map = s.map().unwrap().clone();
        let work = s.reserve_for_host(&map, 1 << 20, 0).unwrap();
        assert_eq!(s.cache_allowance(), before - (1 << 20), "the map is the session's own");
        let (watch, on_worker) = (work.watch(), work.clone());
        drop(work);
        invoke(&r, &mut s, "history.undo", json!({})).unwrap();
        drop(map);
        s.cache_allowance();
        assert!(watch.running() && s.memory().reserved == watch.bytes() && watch.bytes() == 1 << 20);
        drop(on_worker);
        s.cache_allowance();
        assert!(!watch.running() && s.memory().reserved == 0 && watch.bytes() == 0);

        let free = s.cache_allowance();
        let map = s.map().unwrap().clone();
        assert!(matches!(s.reserve_for_host(&map, free / 2, free), Err(crate::ToolError::OverBudget { needed, .. }) if needed == free / 2));
        assert_eq!(s.cache_allowance(), free, "a refusal holds nothing");
        assert!(s.reserve_for_host(&map, free / 2, free / 4).is_ok());
    }
}
