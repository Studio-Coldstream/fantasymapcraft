//! `run-steps`: many commands in one call, for an agent that would otherwise make them one at a time.
//!
//! Each step is a call of its own, run in order as if it had been sent alone: under the same confined authority, admitted, saved
//! and undone by itself. The first one refused ends the run; what was done before it stays, and the answer says which steps were
//! done (each by its number and the words it was given: which name an id is), and whether the last one was refused, waits behind other work, or may or may not have been done (a connection lost on
//! it). A picture does not fit in the answer, nor results past [`MAX_TOLD`]: they are left out and said to be.

use fantasymapcraft_base::Message;
use serde_json::{Value, json};

/// The tool's name.
pub(crate) const RUN: &str = "run-steps";
/// The most steps of one call.
const MAX_STEPS: usize = 256;
/// The most bytes of the steps' results one answer tells; past it a step tells its status and ids.
const MAX_TOLD: usize = 256 << 10;
/// The most of a step's words told past that, and of its ids.
const MAX_BRIEF: usize = 2 << 10;

/// The most characters of the words a step was given that its answer repeats.
const MAX_OF: usize = 60;

/// What came of a step.
pub(crate) enum Step {
    /// Its tool's result, as MCP content.
    Said(Value),
    /// Its answer was lost on the way: it may have been done. Why.
    Lost(String),
}

pub(crate) fn tool() -> Value {
    json!({
        "name": RUN,
        "title": "Run steps",
        "description": Message::new("Run 1 to 256 tools in order. Each step uses literal `params`; later steps cannot refer to earlier results. Each completed edit remains if a later step stops the run. Stop on refusal, pending work, an uncertain outcome or cancellation; inspect the answer before retrying. Pictures and oversized results are omitted: request those tools separately. In the editor, edits also belong to the current request's history group. All map kinds; request lines are at most {bytes} bytes, and each step's parameter limits apply.").with("bytes", crate::MAX_LINE.to_string()).english(),
        "inputSchema": {
            "type": "object",
            "properties": {
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": MAX_STEPS,
                    "description": "The tools to call, first to last.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "tool": { "type": "string", "description": "A tool's name, such as route-draw." },
                            "params": { "type": "object", "description": "Its arguments; none when left out." },
                        },
                        "required": ["tool"],
                        "additionalProperties": false,
                    },
                },
            },
            "required": ["steps"],
            "additionalProperties": false,
        },
        "annotations": { "readOnlyHint": false, "destructiveHint": true },
    })
}

/// Runs the steps `args` names by `call`, until one is not done or `stopped` says the caller took the call back: the answer,
/// and whether some step was not done.
pub(crate) fn run(args: &Value, stopped: &dyn Fn() -> bool, call: &mut dyn FnMut(usize, &str, &Value) -> Step) -> (Value, bool) {
    let steps = args["steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    let refused = |why: String| (json!({ "tool": RUN, "status": "refused", "error": why }), true);
    // Known before anything is done.
    for (i, step) in steps.iter().enumerate() {
        if let Some(k) = step.as_object().and_then(|s| s.keys().find(|k| !["tool", "params"].contains(&k.as_str()))) {
            let k: String = k.chars().take(MAX_OF).collect();
            return refused(format!("Step {}: unknown argument `{k}`; a step takes `tool` and that tool's arguments in `params`.", i + 1));
        }
    }
    let named = steps.iter().all(|s| s["tool"].is_string() && s.get("params").is_none_or(Value::is_object));
    if !(1..=MAX_STEPS).contains(&steps.len()) || !named {
        return refused(format!("`steps` must hold 1 to {MAX_STEPS} steps, each with a `tool` and its `params`."));
    }
    if steps.iter().any(|s| s["tool"] == RUN) {
        return refused(format!("A step cannot be {RUN} itself."));
    }
    let (mut answers, mut done, mut room, mut ended) = (Vec::new(), 0usize, MAX_TOLD, None);
    for (i, step) in steps.iter().enumerate() {
        if stopped() {
            ended = Some("The run was cancelled: the steps after these were not begun.");
            break;
        }
        let mut said = match call(i, step["tool"].as_str().unwrap_or_default(), step.get("params").unwrap_or(&json!({}))) {
            Step::Said(said) => told(&said, &mut room),
            Step::Lost(why) => json!({ "status": "unknown", "error": why }),
        };
        said["step"] = json!(i + 1);
        if let Some(of) = words(&step["params"]) {
            said["for"] = json!(of);
        }
        ended = match said["status"].as_str() {
            Some("refused") => Some("The last step here was refused and not done; those after it were not begun."),
            Some("in_doubt") => Some("What the last step here left is told in its error: look at it before you go on. Those after it were not begun."),
            Some("pending") => {
                Some("The last step here waits for other work in the map and is done after it: do not send it again. Those after it were not begun.")
            }
            Some("unknown") => {
                Some("The answer to the last step here was lost: look whether it was done before you send it again. Those after it were not begun.")
            }
            _ => None,
        };
        answers.push(said);
        if ended.is_some() {
            break;
        }
        done += 1;
    }
    let status = if ended.is_some() { "stopped" } else { "done" };
    let mut body = json!({ "tool": RUN, "status": status, "steps_done": done, "steps_asked": steps.len(), "steps": answers });
    if let Some(why) = ended {
        body["error"] = json!(why);
    }
    (body, ended.is_some())
}

/// What `params` calls the thing they make or change: its text, its name, or the symbol it shows.
fn words(params: &Value) -> Option<String> {
    let of = ["text", "name", "title", "slot", "item"].iter().find_map(|k| params[k].as_str().filter(|s| !s.trim().is_empty()))?;
    Some(of.chars().take(MAX_OF).collect())
}

/// What a step's result says, without its picture, within `room` bytes, which it takes from.
fn told(said: &Value, room: &mut usize) -> Value {
    let refused = said["isError"] == json!(true);
    let blocks = said["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let text = blocks.iter().find_map(|b| b["text"].as_str()).unwrap_or_default();
    let mut out = match serde_json::from_str::<Value>(text) {
        Ok(v) if v.is_object() => v,
        // Words alone: an error, or what a tool has to say.
        _ => json!({ "status": "done", if refused { "error" } else { "said" }: text }),
    };
    if refused && out["status"] != "in_doubt" {
        out["status"] = json!("refused");
    }
    if blocks.iter().any(|b| b["type"] == "image") {
        out["picture"] = json!("left out: call this tool alone to see it");
    }
    if out["notices"].as_array().is_some_and(Vec::is_empty)
        && let Some(o) = out.as_object_mut()
    {
        o.remove("notices");
    }
    let size = out.to_string().len();
    if size <= *room {
        *room -= size;
        return out;
    }
    let mut brief = json!({ "tool": out["tool"], "status": out["status"], "left_out": "this step's result is too long to tell here: read it by a call alone" });
    if let Some(why) = out["error"].as_str() {
        brief["error"] = json!(why.chars().take(MAX_BRIEF).collect::<String>());
    }
    if out["result"]["ids"].is_object() && out["result"]["ids"].to_string().len() <= MAX_BRIEF {
        brief["result"] = json!({ "ids": out["result"]["ids"] });
    }
    brief
}

#[cfg(test)]
mod tests {
    use craft_mcp_server::text_result;

    use super::*;

    /// A step whose answer was lost is told as one that may have been done, one that waits as waiting, and no step follows either;
    /// long results are cut to a bounded answer that still says how each step went.
    #[test]
    fn a_lost_or_waiting_step_ends_the_run_and_long_results_are_left_out() {
        let steps = |n: usize| json!({ "steps": vec![json!({ "tool": "layer-add" }); n] });
        let result = |status: &str, long: usize| {
            text_result(json!({ "tool": "t", "status": status, "result": { "ids": { "layer": 7 }, "all": "x".repeat(long) } }).to_string(), false)
        };
        for (second, told) in [("unknown", "may"), ("pending", "waits"), ("in_doubt", "look at it")] {
            let mut asked = 0;
            let (body, failed) = run(&steps(3), &|| false, &mut |i, _, _| {
                asked += 1;
                match (i, second) {
                    (0, _) => Step::Said(result("done", 0)),
                    (_, "in_doubt") => Step::Said(text_result(json!({ "tool": "t", "status": "in_doubt", "error": "what is where" }).to_string(), true)),
                    (_, "pending") => Step::Said(result("pending", 0)),
                    _ => Step::Lost("it may have been done".into()),
                }
            });
            assert!(failed && asked == 2 && body["steps_done"] == 1 && body["steps"][1]["status"] == second, "{body}");
            assert!(body.to_string().contains(told) && !body.to_string().contains("refused"), "{body}");
        }
        let (body, failed) = run(&steps(MAX_STEPS), &|| false, &mut |_, _, _| Step::Said(result("done", MAX_TOLD / 3)));
        assert!(!failed && body["steps_done"] == MAX_STEPS && body.to_string().len() < 2 * MAX_TOLD);
        let last = &body["steps"][MAX_STEPS - 1];
        assert!(last["status"] == "done" && last["result"]["ids"]["layer"] == 7 && last["left_out"].is_string(), "{last}");
        // Taken back after the first.
        let asked = std::cell::Cell::new(0);
        let (body, _) = run(&steps(3), &|| asked.get() == 1, &mut |_, _, _| {
            asked.set(asked.get() + 1);
            Step::Said(result("done", 0))
        });
        assert!(body["steps_done"] == 1 && asked.get() == 1, "{body}");
    }
}
