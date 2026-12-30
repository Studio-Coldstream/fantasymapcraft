//! The replay of a session of commands (R5 DT): generation, outline to land, biomes, rivers,
//! scatter, roads, realms and labels, each through its command as an agent calls it
//! ([`crate::reference`]).
//!
//! Every run is one session of every tool's registry with the hosts' packs, look and label fonts.
//! One run calls the scheduler until it rests after each command, on one worker; one does on many;
//! one never calls it, so its commands find nothing worked out ahead. All must make the same map.
//! After each command the map's semantic hash and the command's result are hashed, and at the end
//! the display list the exports draw. Commands that write files are left out, and so are pictures
//! (`render.preview`'s image): what is compared is the map and its geometry.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use fantasymapcraft_base::Parallel;
use fantasymapcraft_derive::{Brushes, Budget, CancelToken, Lod, NoProgress, Partition, View, ViewId, Work, build_painted_list, pinned_packs};
use fantasymapcraft_doc::MapKind;
use fantasymapcraft_engine::{Authority, Caller, Effects, Session};
use fantasymapcraft_geom::BooleanBudget;
use serde_json::Value;

use super::{CaseResult, Config, Difference, MAX_CALLS, Output, SETTLE, Threads, first_difference, hash_of, say};
use crate::reference::{Draft, filled};

/// How a run works between the commands.
#[derive(Clone, Copy)]
enum Between {
    /// The scheduler until it rests, on this many workers.
    Rest(usize),
    Nothing,
}

impl Between {
    fn name(self) -> String {
        match self {
            Between::Rest(1) => "1 worker".into(),
            Between::Rest(n) => format!("{n} workers"),
            Between::Nothing => "no scheduler call".into(),
        }
    }
}

/// The session that ran `commands`, each before `deadline`, on `map` if there is one, and the results they named (`as`) with those of
/// `results`.
pub(crate) fn made(
    commands: &[Value],
    on: (Option<fantasymapcraft_doc::Map>, Vec<Arc<fantasymapcraft_pack::Pack>>),
    results: BTreeMap<String, Value>,
    deadline: Instant,
) -> Result<(Session, BTreeMap<String, Value>), String> {
    replay_on(commands, on, results, Between::Nothing, false, &Threads::new(1), deadline).map(|(s, _, results)| (s, results))
}

/// What a [`replay`] gives: the session, each command's hashes, and the results they named.
type Replayed = (Session, Vec<Output>, BTreeMap<String, Value>);

/// The session that ran `commands`, and each one's hashes; `inject` moves the last symbol placed a little, the test hook.
fn replay(commands: &[Value], between: Between, inject: bool, threads: &Threads, deadline: Instant) -> Result<Replayed, String> {
    let packs = fantasymapcraft_tools::packs::host_packs().map_err(|e| say(&e))?;
    replay_on(commands, (None, packs.into()), BTreeMap::new(), between, inject, threads, deadline)
}

/// [`replay`] on `map`, where there is one, with `packs` loaded, whose commands may name `results`.
fn replay_on(
    commands: &[Value],
    (map, packs): (Option<fantasymapcraft_doc::Map>, Vec<Arc<fantasymapcraft_pack::Pack>>),
    mut results: BTreeMap<String, Value>,
    between: Between,
    inject: bool,
    threads: &Threads,
    deadline: Instant,
) -> Result<Replayed, String> {
    let mut packs = packs;
    for kept in crate::golden::packs()?.into_iter().filter(|p| !p.is_ours()) {
        if !packs.iter().any(|p| p.key() == kept.key()) {
            packs.push(kept);
        }
    }
    let registry = fantasymapcraft_tools::registry().map_err(|e| format!("{e:?}"))?;
    // The host's look for the kind of map the session makes, as the editor and the CLI start it.
    let kind = map.as_ref().map(fantasymapcraft_doc::Map::kind).unwrap_or(
        match commands.first().filter(|c| c["tool"] == "map.new").and_then(|c| c["args"]["kind"].as_str()) {
            Some("city") => MapKind::City,
            Some("battle") => MapKind::Battle,
            _ => MapKind::World,
        },
    );
    let look = fantasymapcraft_tools::packs::host_look(kind).map_err(|e| say(&e))?;
    let fonts = fantasymapcraft_tools::host_fonts();
    let new = match map {
        Some(map) => Session::with_map(map, None).map_err(|e| format!("{e:?}"))?,
        None => Session::new(),
    };
    let mut s = new.with_look(look).with_packs(packs).with_fonts(fonts);
    let authority = Authority::with_files(Caller::Mcp, Arc::new(Draft::new()?));
    let last_symbol = commands.iter().rposition(|c| c["tool"] == "symbol.place");
    let mut outputs = Vec::new();
    for (i, command) in commands.iter().enumerate() {
        let tool = command["tool"].as_str().ok_or_else(|| format!("command {}: no tool", i + 1))?;
        let name = format!("command {} {tool}", i + 1);
        if Instant::now() > deadline {
            return Err(format!("{name}: past the case's deadline"));
        }
        let spec = registry.get(tool).ok_or_else(|| format!("{name}: no such command"))?;
        if spec.effects.contains(Effects::WRITES_FILES) {
            continue;
        }
        let mut args = filled(&command["args"], &results).map_err(|e| format!("{name}: {e}"))?;
        if inject && last_symbol == Some(i) {
            args["x"] = args["x"].as_f64().map_or(Value::Null, |x| (x + 0.5).into());
        }
        let out = registry.invoke(&mut s, tool, args, &authority, &CancelToken::new(), &NoProgress).map_err(|e| format!("{name}: {}", say(&e)))?;
        if let Between::Rest(_) = between {
            rest(&mut s, threads, deadline).map_err(|e| format!("{name}: {e}"))?;
        }
        let map = s.map().ok_or_else(|| format!("{name}: no map"))?.semantic_hash().to_string();
        outputs.push(Output { name: format!("{name}: map"), hash: map });
        let notices: Vec<String> = out.notices.iter().map(|n| n.english()).collect();
        outputs.push(Output { name: format!("{name}: result"), hash: hash_of(&(&out.value, notices))? });
        if let Some(name) = command["as"].as_str() {
            results.insert(name.to_owned(), out.value);
        }
    }
    Ok((s, outputs, results))
}

/// One run of `commands`, with the list its map is drawn from at the end ([`replay`]).
fn run(commands: &[Value], between: Between, inject: bool, deadline: Instant) -> Result<(Vec<Output>, (usize, usize)), String> {
    let threads = Threads::new(if let Between::Rest(n) = between { n } else { 1 });
    let (s, mut outputs, _) = replay(commands, between, inject, &threads, deadline)?;
    let map = s.map().ok_or("no map")?;
    if map.kind() != MapKind::World {
        outputs.splice(0..0, footprints(map)?);
    }
    let look = s.look().ok_or("no look")?;
    let pinned = pinned_packs(map);
    let brushes = Brushes { packs: s.packs(), pinned: &pinned, edge_lod: fantasymapcraft_region::Lod::FULL, compose: BooleanBudget::default() };
    let view = View { id: ViewId(1), map, packs: s.packs(), fonts: fantasymapcraft_tools::host_fonts(), workers: &threads };
    let cancel = CancelToken::new();
    let mut work = Work::new(Budget::default(), &cancel, &NoProgress);
    let built = build_painted_list(view, look, &brushes, Lod::FULL, map.meta().extent, &Partition::none(), &mut work)
        .map_err(|e| format!("the display list: {}", say(&e)))?;
    outputs.push(Output { name: "display list".into(), hash: hash_of(&(&built.list, &built.notices))? });
    if Instant::now() > deadline {
        return Err("the display list: past the case's deadline".into());
    }
    Ok((outputs, threads.most()))
}

/// A town's or a dungeon's ids and footprints (#870, HP-09 §5 test 6): an output for every object, by layer, named by
/// its id, layer and name and hashing all it stores (its outline, steps or placement and what it
/// shows). First among the outputs, so a comparison of two targets names the first object that differs
/// rather than the first command whose map does.
fn footprints(map: &fantasymapcraft_doc::Map) -> Result<Vec<Output>, String> {
    let mut out = Vec::new();
    for core in map.layers() {
        for id in core.nodes.iter().flat_map(|n| n.objects().iter().copied()) {
            let o = map.object(id).ok_or_else(|| format!("object {} is in a layer but not on the map", id.raw()))?;
            out.push(Output { name: format!("object {} in {} ({}): footprint", id.raw(), core.kind.id(), o.name()), hash: hash_of(o.content())? });
        }
    }
    Ok(out)
}

/// The scheduler called on `p` until it rests.
fn rest(s: &mut Session, p: &dyn Parallel, deadline: Instant) -> Result<(), String> {
    for _ in 0..MAX_CALLS {
        if Instant::now() > deadline {
            return Err("past the case's deadline".into());
        }
        let r = s.work(p, SETTLE).map_err(|e| say(&e))?;
        if r.backlog == 0 && r.ran == [0, 0, 0] && !r.overload.is_simplified() {
            return Ok(());
        }
    }
    Err(format!("the scheduler did not come to rest in {MAX_CALLS} calls"))
}

/// Every run of `commands`, at once, compared with the one on one worker; `result` filled in.
pub(super) fn run_case(commands: &[Value], config: &Config, inject: bool, deadline: Instant, mut result: CaseResult) -> CaseResult {
    let plan = [Between::Rest(1), Between::Rest(config.workers), Between::Nothing];
    let runs: Vec<_> = std::thread::scope(|scope| {
        let handles = plan.map(|b| scope.spawn(move || run(commands, b, inject && matches!(b, Between::Rest(n) if n > 1), deadline)));
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err("the run panicked".into()))).collect()
    });
    for (between, r) in plan.into_iter().zip(runs) {
        let (outputs, most) = match r {
            Ok(r) => r,
            Err(e) => {
                result.error = Some(format!("{}: {e}", between.name()));
                return result;
            }
        };
        result.runs += 1;
        result.jobs_per_call = result.jobs_per_call.max(most.0);
        result.threads = result.threads.max(most.1);
        if result.outputs.is_empty() {
            result.outputs = outputs;
        } else if let Some(output) = first_difference(&result.outputs, &outputs) {
            result.difference = Some(Difference { run: between.name(), against: plan[0].name(), output });
            return result;
        }
    }
    result
}
