//! The reference World map (R5 AU2) as a session of commands: `testdata/reference/world.json`, one
//! command a line with `tool`, `args`, `as` (a name for its result) and `why`. An argument
//! `"$name/path"` is what an earlier result has at that path. The CLI's tests make the map through
//! the MCP server; the determinism replay runs the session on every target. Beside it, a small town
//! (`testdata/reference/town.json`, #870: rows, a quarter with its back buildings and trees, a wall
//! with gates, landmarks, a bridge, a pier, a key and street edits), which only the determinism replay runs, and a
//! dungeon (`testdata/reference/dungeon.json`, R7's exit check: every command only a Battle map has).

use std::collections::BTreeMap;

use fantasymapcraft_base::io;
use serde_json::Value;

/// The session's file.
pub const SESSION: &str = include_str!("../testdata/reference/world.json");

/// The session's commands.
pub fn steps() -> Result<Vec<Value>, String> {
    serde_json::from_str(SESSION).map_err(|e| format!("the reference session: {e}"))
}

/// The town's session.
pub const TOWN: &str = include_str!("../testdata/reference/town.json");

/// The town's commands.
pub fn town_steps() -> Result<Vec<Value>, String> {
    serde_json::from_str(TOWN).map_err(|e| format!("the reference town: {e}"))
}

/// The dungeon's session.
pub const DUNGEON: &str = include_str!("../testdata/reference/dungeon.json");

/// The dungeon's commands.
pub fn dungeon_steps() -> Result<Vec<Value>, String> {
    serde_json::from_str(DUNGEON).map_err(|e| format!("the reference dungeon: {e}"))
}

/// `args` with every `"$name/path"` replaced by what it refers to in `results`.
pub fn filled(args: &Value, results: &BTreeMap<String, Value>) -> Result<Value, String> {
    Ok(match args {
        Value::String(s) => match s.strip_prefix('$') {
            None => args.clone(),
            Some(of) => {
                let found = of.split_once('/').and_then(|(name, path)| results.get(name)?.pointer(&format!("/{path}")));
                found.ok_or_else(|| format!("no earlier result has {s}"))?.clone()
            }
        },
        Value::Array(a) => Value::Array(a.iter().map(|v| filled(v, results)).collect::<Result<_, _>>()?),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| Ok((k.clone(), filled(v, results)?))).collect::<Result<_, String>>()?),
        _ => args.clone(),
    })
}

/// The one file the session reads, a draft of its own, stood in for by a small picture: whatever
/// is asked for is that picture, and nothing can be written.
pub struct Draft(Vec<u8>);

impl Draft {
    pub fn new() -> Result<Draft, String> {
        let mut bytes = Vec::new();
        png::Encoder::new(&mut bytes, 2, 2).write_header().and_then(|mut w| w.write_image_data(&[0, 90, 180, 250])).map_err(|e| e.to_string())?;
        Ok(Draft(bytes))
    }
}

impl io::Authority for Draft {
    fn describe(&self) -> io::AuthorityKind {
        io::AuthorityKind::User
    }
    fn open_read(&self, _: &io::PathRequest) -> Result<Box<dyn io::Source>, io::IoRefusal> {
        Ok(Box::new(Draft(self.0.clone())))
    }
    fn replace_target(&self, _: &io::PathRequest) -> Result<io::ReplaceTarget, io::IoRefusal> {
        Err(io::IoRefusal::new(io::RefusalKind::Denied, "read only"))
    }
}

impl io::Source for Draft {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, io::IoRefusal> {
        let n = buf.len().min(self.0.len());
        for (to, from) in buf.iter_mut().zip(self.0.drain(..n)) {
            *to = from;
        }
        Ok(n)
    }
}
