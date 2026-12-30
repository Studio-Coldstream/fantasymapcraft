//! A command an automation client asks for from outside the session's thread (architecture §4.2,
//! `mcp --connect`): what carries it to the host that holds the session, and its answer back.

use serde_json::Value;

use crate::error::Refusal;
use crate::tool::Outcome;
use crate::tx::Authority;

/// How an [`AgentCall`] is answered.
type Answer = Box<dyn FnOnce(Result<Outcome, Refusal>) + Send>;

/// One command for the host to run, under the client's own [`Authority`] (its confined files and
/// its request), never the host's. Dropped unanswered, whoever waits learns that too.
pub struct AgentCall {
    /// The command's id.
    pub tool: &'static str,
    pub params: Value,
    pub authority: Authority,
    answer: Answer,
}

impl AgentCall {
    pub fn new(tool: &'static str, params: Value, authority: Authority, answer: impl FnOnce(Result<Outcome, Refusal>) + Send + 'static) -> AgentCall {
        AgentCall { tool, params, authority, answer: Box::new(answer) }
    }

    /// Answers it: an edit once it has committed, anything else when it is done.
    pub fn answer(self, result: Result<Outcome, Refusal>) {
        (self.answer)(result);
    }
}

/// An automation client as the person sees it: its name and what files it may reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentClient {
    pub name: String,
    pub read_roots: Vec<String>,
    pub write_roots: Vec<String>,
}
