//! Automation in the open editor (R5 AU3, architecture §4.2 `mcp --connect`): the commands of
//! clients the user let in, run on the map they have open.
//!
//! The host brings the connection ([`Automation`]); off until the user turns it on, each launch.
//! A client's command is a registered command like any other, admitted on the frame under the
//! client's own authority (its confined files, its request), never the user's. An edit is answered
//! once it has committed; a job or a preview runs off the frame, one at a time, beside the user's
//! own. What the user made is theirs to undo: a client's undo and redo reach only automation's own
//! steps, and it unlocks nothing.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use fantasymapcraft_base::{Message, ObjectId, TxId};
use fantasymapcraft_derive::{CancelToken, NoProgress};
use fantasymapcraft_engine::tools::history::{REDO_TO, UNDO_TO};
use fantasymapcraft_engine::{Admission, AgentCall, AgentClient, Call, Caller, Outcome, Refusal, Settled, ToolError, TxState};

use super::Editor;
use crate::i18n::{tr, trf};
use crate::jobs::Job;

/// Lets automation clients on this computer reach the editor.
pub trait Automation {
    /// Starts taking clients; each command arrives on the receiver after `wake` was called.
    fn start(&mut self, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Receiver<AgentCall>, String>;
    /// Stops: once it returns, no command arrives on the receiver any more. Those that did can still be answered, and then every client is
    /// disconnected.
    fn stop(&mut self);
    /// The clients connected now.
    fn clients(&self) -> Vec<AgentClient>;
    /// What starts a client, on this computer: the program that came with this one, by its place where that is known, and what it is given first.
    fn program(&self) -> Vec<String> {
        vec!["fantasymapcraft-cli".to_owned()]
    }
}

/// What clients asked for that has no answer yet.
#[derive(Default)]
pub(crate) struct Agents {
    host: Option<Box<dyn Automation>>,
    /// While automation is on.
    calls: Option<Receiver<AgentCall>>,
    /// Calls heard and not begun, with the adoption of the map that was open then (none where none was), which they are for: they wait while filled
    /// areas are arranged.
    waiting: VecDeque<(Option<u64>, AgentCall)>,
    /// Edits admitted, with the adoption their transaction belongs to.
    edits: Vec<(u64, TxId, AgentCall)>,
    job: Option<(Job, AgentCall)>,
    /// Jobs asked for while another runs, with the adoption of the map they were asked of.
    jobs: VecDeque<(u64, AgentCall)>,
    /// The request last announced.
    announced: u64,
    /// What was locked for automation, to be unlocked again.
    locked: Vec<ObjectId>,
}

impl Agents {
    /// The map in which things were locked is no longer open.
    pub(crate) fn forget_locked(&mut self) {
        self.locked.clear();
    }
}

impl Agents {
    /// Whether a frame is needed for a job.
    pub(crate) fn busy(&self) -> bool {
        self.job.is_some()
    }

    pub(crate) fn cancel_job(&self) {
        if let Some((job, _)) = &self.job {
            job.cancel();
        }
    }
}

impl Editor {
    /// Gives the editor the connection automation uses; without one the File menu does not offer it.
    pub fn set_automation(&mut self, host: Box<dyn Automation>) {
        self.agents.host = Some(host);
    }

    pub(crate) fn may_automate(&self) -> bool {
        self.agents.host.is_some()
    }

    /// Whether automation clients can connect now.
    pub fn automation_on(&self) -> bool {
        self.agents.calls.is_some()
    }

    pub(crate) fn automation_clients(&self) -> Vec<AgentClient> {
        self.agents.host.as_ref().filter(|_| self.automation_on()).map(|h| h.clients()).unwrap_or_default()
    }

    pub fn start_automation(&mut self, ctx: &egui::Context) {
        let Some(host) = &mut self.agents.host else { return };
        let ctx = ctx.clone();
        match host.start(Arc::new(move || ctx.request_repaint())) {
            Ok(calls) => {
                self.agents.calls = Some(calls);
                self.say(tr("Automation is on: programs you start on this computer can connect and change the open map until you stop it."));
            }
            Err(why) => self.warn(trf("Automation could not start: {why}", &[("why", &why)])),
        }
    }

    /// Lets no client in any more. Edits already admitted stay, as any edit, to be undone in History, and are answered as they settle; so is a job
    /// under way, which is cancelled. What had not begun is refused.
    pub fn stop_automation(&mut self) {
        // First: what arrives until then is heard and answered, and nothing after it.
        if let Some(host) = &mut self.agents.host {
            host.stop();
        }
        self.hear_agents();
        let jobs = std::mem::take(&mut self.agents.jobs).into_iter().map(|(_, call)| call);
        for call in std::mem::take(&mut self.agents.waiting).into_iter().map(|(_, call)| call).chain(jobs) {
            refuse(call, "The person stopped automation before this began.");
        }
        self.agents.cancel_job();
        self.agents.calls = None;
        self.say(tr("Automation is off."));
    }

    /// What it lets programs do, said before it is on.
    pub(crate) fn automation_allows() -> &'static str {
        tr(
            "Programs you start on this computer, an assistant say, can then change the open map until you stop it. They cannot open, save or close maps, undo your work or unlock it. Other files they read and write only in the folders they are started with.",
        )
    }

    /// The command that connects a program, and what it is given: `FOLDER` stands for the person's own.
    fn automation_words(&self) -> Option<Vec<String>> {
        let rest = ["mcp", "--connect", "--automation-read-root", "FOLDER", "--automation-write-root", "FOLDER"];
        Some(self.agents.host.as_ref()?.program().into_iter().chain(rest.map(str::to_owned)).collect())
    }

    /// The same as assistants take it in their settings, whatever stands in the program's path.
    pub(crate) fn automation_settings(&self) -> Option<String> {
        let words = self.automation_words()?;
        let (command, args) = words.split_first()?;
        serde_json::to_string_pretty(&serde_json::json!({ "mcpServers": { "fantasymapcraft": { "command": command, "args": args } } })).ok()
    }

    /// The same as a line of this system's shell.
    pub(crate) fn automation_line(&self) -> Option<String> {
        Some(shell_line(&self.automation_words()?, cfg!(windows)))
    }

    /// Whether what was locked for automation is still so, some of it.
    pub(crate) fn locked_for_automation(&self) -> bool {
        self.session.map().is_some_and(|map| self.agents.locked.iter().any(|id| map.object(*id).is_some_and(|o| o.locked())))
    }

    /// Locks everything on the map that is not, as one step: no command changes what is locked, and no client unlocks it.
    pub(crate) fn lock_for_automation(&mut self) {
        let Some(map) = self.newest() else { return };
        // A fill's symbols are locked with it, and what is in a locked layer is kept by that.
        let open = |o: &&std::sync::Arc<fantasymapcraft_doc::Object>| {
            fantasymapcraft_tools::object::fill_owner(&map, o).is_none() && !crate::canvas::points::is_object_locked(&map, o.id())
        };
        let ids: Vec<ObjectId> = map.objects().iter().filter(open).map(|o| o.id()).collect();
        if ids.is_empty() {
            return self.say(tr("Nothing on the map is unlocked."));
        }
        if self.edit_many("object.set_locked", &ids, &serde_json::json!({ "locked": true })) {
            let n = ids.len() as u64;
            self.agents.locked = ids;
            let what = crate::i18n::message(&Message::plural("Locked {n} thing.", "Locked {n} things.", n));
            let more = tr("Automation cannot change, move or delete them. It can still add things, over them too. Undo takes the lock away.");
            self.say_edit(format!("{what} {more}"));
        }
    }

    /// Unlocks again what that locked, as far as it is there.
    pub(crate) fn unlock_after_automation(&mut self) {
        let Some(map) = self.newest() else { return };
        let ids: Vec<ObjectId> = std::mem::take(&mut self.agents.locked).into_iter().filter(|id| map.object(*id).is_some_and(|o| o.locked())).collect();
        if !ids.is_empty() && self.edit_many("object.set_locked", &ids, &serde_json::json!({ "locked": false })) {
            self.say_edit(crate::i18n::message(&Message::plural("Unlocked {n} thing.", "Unlocked {n} things.", ids.len() as u64)));
        }
    }

    /// Runs what clients asked for since the last frame and answers the jobs that ended.
    pub(crate) fn poll_agents(&mut self) {
        self.answer_withdrawn();
        self.hear_agents();
        for (meant, call) in std::mem::take(&mut self.agents.waiting) {
            if meant != self.agents_map() {
                refuse(call, if meant.is_some() { "The person closed the map before this began." } else { "The person opened a map before this began." });
            } else if self.arranging.is_some() {
                // Filled areas being arranged are one step: what is asked for meanwhile comes after it.
                self.agents.waiting.push_back((meant, call));
            } else {
                self.run_agent(call);
            }
        }
        if let Some((mut job, call)) = self.agents.job.take() {
            match self.job_ended(&mut job) {
                None => self.agents.job = Some((job, call)),
                Some(done) => {
                    self.canvas.allowance_for = None;
                    call.answer(done.map(|o| *o).map_err(|error| Refusal { error, status: None }));
                }
            }
        }
        // Those refused give way at once to the next: no later frame is promised for them.
        while self.agents.job.is_none()
            && let Some((adoption, call)) = self.agents.jobs.pop_front()
        {
            if adoption == self.adoptions {
                self.start_agent_job(call);
            } else {
                refuse(call, "The person closed the map before this began.");
            }
        }
    }

    /// The map open now, as a client's call is meant for it.
    fn agents_map(&self) -> Option<u64> {
        self.session.map().map(|_| self.adoptions)
    }

    /// Takes in what clients asked for, as meant for the map open now: also right before it is closed or another takes its place.
    pub(crate) fn hear_agents(&mut self) {
        let meant = self.agents_map();
        if let Some(calls) = &self.agents.calls {
            self.agents.waiting.extend(calls.try_iter().map(|call| (meant, call)));
        }
    }

    fn run_agent(&mut self, call: AgentCall) {
        let Some(spec) = self.registry.get(call.tool).copied() else {
            return refuse(call, "The editor has no such command.");
        };
        if matches!(spec.id, "map.new" | "map.save") {
            return refuse(call, "The person makes, opens and saves maps in the editor; ask them to.");
        }
        if self.setting() {
            return refuse(call, "The editor is making a new map: try again in a moment.");
        }
        if spec.runs_apart() {
            return self.agents.jobs.push_back((self.adoptions, call));
        }
        let locks = match call.tool {
            "layer.set_locked" => call.params.get("on"),
            "object.set_locked" | "paper.adjust_reference" => call.params.get("locked"),
            _ => None,
        };
        if locks == Some(&serde_json::Value::Bool(false)) {
            return refuse(call, "What is locked is kept from automation: ask the person to unlock it.");
        }
        match self.admit_as(&call.authority, call.tool, call.params.clone()) {
            Ok(Admission::Pending { admitted, .. }) => {
                if let Some(request) = call.authority.request().filter(|r| r.id != self.agents.announced) {
                    self.agents.announced = request.id;
                    let now = self.time_now();
                    let name = self.told_steps.request_name(request, &now);
                    self.say(trf("Automation is changing the map: {request}", &[("request", &name)]));
                }
                self.agents.edits.push((self.adoptions, admitted.tx, call));
            }
            Ok(Admission::Done(outcome)) => {
                self.withdrawn(&outcome);
                call.answer(Ok(*outcome));
            }
            Err(r) => call.answer(Err(r)),
        }
    }

    /// Why `tool` is not a client's to run now: an undo or redo that takes a step no automation
    /// client made. Asked right before each admission ([`Editor::admit_as`]), since a wait for the
    /// disk commits steps.
    pub(super) fn takes_the_persons(&self, tool: &str, params: &serde_json::Value) -> Option<ToolError> {
        self.reaches_a_persons_step(tool, params).then(|| {
            ToolError::Failed(Message::new(
                "That would undo or redo a change the person made, which is theirs to do; undo and redo reach only automation's own steps.",
            ))
        })
    }

    fn reaches_a_persons_step(&self, tool: &str, params: &serde_json::Value) -> bool {
        let person = |caller: Caller| caller != Caller::Mcp;
        let history = self.session.history();
        let to = params.get("command").and_then(serde_json::Value::as_u64);
        let up_to = |steps: &mut dyn Iterator<Item = &fantasymapcraft_engine::Step>| {
            for step in steps {
                if person(step.origin.caller) {
                    return true;
                }
                if Some(step.command.get()) == to {
                    return false;
                }
            }
            false
        };
        match tool {
            "history.undo" => match self.pending.last() {
                Some(p) => person(p.caller),
                None => history.undo_steps().next_back().is_some_and(|s| person(s.origin.caller)),
            },
            "history.redo" => history.redo_steps().next().is_some_and(|s| person(s.origin.caller)),
            // A pending edit is undone with the steps before it.
            UNDO_TO => self.pending.iter().any(|p| person(p.caller)) || up_to(&mut history.undo_steps().rev()),
            REDO_TO => up_to(&mut history.redo_steps()),
            _ => false,
        }
    }

    fn start_agent_job(&mut self, call: AgentCall) {
        let title = self.registry.get(call.tool).map_or(call.tool, |s| s.title);
        let cancel = CancelToken::new();
        let how = Call { invocation: None, authority: &call.authority, cancel: &cancel, progress: &NoProgress };
        match self.registry.prepare_job(&mut self.session, call.tool, call.params.clone(), &how) {
            Ok(prepared) => {
                let job = Job::start(prepared, title, call.authority.clone());
                // The reservation changes what the canvas may keep.
                self.canvas.allowance_for = None;
                self.agents.job = Some((job, call));
            }
            Err(r) => call.answer(Err(r)),
        }
    }

    /// Answers the edits that `settled`.
    pub(crate) fn answer_agents(&mut self, settled: &[Settled]) {
        for s in settled {
            let Some(i) = self.agents.edits.iter().position(|(adoption, tx, _)| *adoption == self.adoptions && *tx == s.tx()) else { continue };
            let (_, _, call) = self.agents.edits.swap_remove(i);
            call.answer(match s {
                Settled::Committed(c) => Ok(Outcome::clone(&c.outcome)),
                Settled::Failed { error, .. } | Settled::InDoubt { error, .. } => Err(Refusal { error: error.clone(), status: None }),
            });
        }
    }

    /// Answers the edits that will never settle: undone while they were pending, or on a map that
    /// is no longer the one open.
    fn answer_withdrawn(&mut self) {
        for (adoption, tx, call) in std::mem::take(&mut self.agents.edits) {
            if adoption != self.adoptions {
                refuse(call, "The person closed the map before this edit was kept.");
            } else if self.session.state(tx).is_some_and(|s| matches!(s, TxState::Open | TxState::Sealed | TxState::Committing)) {
                self.agents.edits.push((adoption, tx, call));
            } else {
                refuse(call, "This edit was undone before it was kept.");
            }
        }
    }
}

/// `words` as one line of a shell, each taken as it is written: of PowerShell on Windows, else of a POSIX one.
fn shell_line(words: &[String], powershell: bool) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:+".contains(c) || powershell && c == '\\';
    let word = |w: &String| {
        if !w.is_empty() && w.chars().all(plain) {
            w.clone()
        } else if powershell {
            // It ends a quoted word at any of these.
            let doubled: String = w.chars().flat_map(|c| std::iter::repeat_n(c, if matches!(c, '\'' | '\u{2018}'..='\u{201b}') { 2 } else { 1 })).collect();
            format!("'{doubled}'")
        } else {
            format!("'{}'", w.replace('\'', "'\\''"))
        }
    };
    let line = words.iter().map(word).collect::<Vec<_>>().join(" ");
    // PowerShell prints a quoted word at the start; the sign has it run.
    if powershell && line.starts_with('\'') { format!("& {line}") } else { line }
}

fn refuse(call: AgentCall, why: &'static str) {
    call.answer(Err(Refusal { error: ToolError::Failed(Message::new(why)), status: None }));
}

#[cfg(test)]
mod tests {
    use super::shell_line;

    /// A program in a folder of any name is started as it is by the line to copy, with what it is given: nothing in a word means anything to the shell.
    #[test]
    fn a_posix_shell_takes_every_word_as_it_is() {
        let line = |program: &str| shell_line(&[program.to_owned(), "mcp".to_owned()], false);
        assert_eq!(line("/usr/bin/fantasymapcraft-cli"), "/usr/bin/fantasymapcraft-cli mcp");
        assert_eq!(line("/home/o'neil/$HOME `x` \"maps\"/cli"), "'/home/o'\\''neil/$HOME `x` \"maps\"/cli' mcp");
        assert_eq!(line(""), "'' mcp");
    }

    #[test]
    fn powershell_runs_a_quoted_program_and_ends_no_word_early() {
        let line = |program: &str| shell_line(&[program.to_owned(), "mcp".to_owned()], true);
        assert_eq!(line(r"C:\Tools\fantasymapcraft-cli.exe"), r"C:\Tools\fantasymapcraft-cli.exe mcp");
        assert_eq!(line(r"C:\Program Files\O'Neil\cli.exe"), r"& 'C:\Program Files\O''Neil\cli.exe' mcp");
        assert_eq!(line("C:\\a\u{2019} $b"), "& 'C:\\a\u{2019}\u{2019} $b' mcp");
    }
}
