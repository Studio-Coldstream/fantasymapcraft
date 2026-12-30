//! The guide is the input, rather than a second copy of its examples.
use std::collections::BTreeMap;
use std::sync::{Arc, mpsc::sync_channel};

use craft_mcp_server::Tools;
use fantasymapcraft_base::{WallClock, io};
use fantasymapcraft_engine::DurableOptions;
use fantasymapcraft_format::Stamp;
use fantasymapcraft_mcp::{McpServer, Setup};
use fantasymapcraft_platform::authority::ConfinedAuthority;
use fantasymapcraft_testkit::reference::filled;
use serde_json::Value;

struct Still;
impl WallClock for Still {
    fn unix_ms(&self) -> i64 {
        1_800_000_000_000
    }
}

/// Runs the transcript, and gives each call's tool with its result.
fn replay(kind: &str) -> Vec<(String, Value)> {
    let guide = include_str!("../../../../docs/guide.md");
    let marker = format!("```json agent-{kind}\n");
    let transcript = guide.split_once(&marker).unwrap_or_else(|| panic!("the guide has no {kind} agent transcript")).1.split_once("```").unwrap().0;
    let steps: Vec<Value> = serde_json::from_str(transcript).unwrap();
    assert!(!steps.is_empty());
    let scratch = crate::Scratch::new(&format!("guide-{kind}"));
    let roots = vec![scratch.w("")];
    let files = ConfinedAuthority::new(&roots, &roots, &[]).unwrap();
    let stamp = Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    let (output, _read) = sync_channel(256);
    let mut server = McpServer::new(
        Setup {
            files: Arc::new(files),
            recovery: Box::new(|_| Err(io::IoRefusal::new(io::RefusalKind::Denied, "no recovery folder in this test"))),
            durable: DurableOptions::new(stamp.clone(), Arc::new(Still)),
            stamp,
            nonce: [3; 16],
            version: "test",
            reopen: None,
            packs: Vec::new(),
        },
        output,
    )
    .unwrap();
    let (mut results, mut told) = (BTreeMap::new(), Vec::new());
    for (i, step) in steps.iter().enumerate() {
        let tool = step["tool"].as_str().unwrap();
        let params = filled(&step["params"], &results).unwrap();
        let reply = server.call(tool, &params);
        assert_ne!(reply["isError"], true, "{kind} step {i}, {tool}: {reply}");
        let text = reply["content"].as_array().unwrap().iter().find(|c| c["type"] == "text").unwrap()["text"].as_str().unwrap();
        let body: Value = serde_json::from_str(text).unwrap();
        assert!(matches!(body["status"].as_str(), Some("done" | "committed")), "{kind} step {i}, {tool}: {body}");
        if let Some(name) = step["as"].as_str() {
            results.insert(name.to_owned(), body["result"].clone());
        }
        told.push((tool.to_owned(), body["result"].clone()));
    }
    let saved = scratch.w(&format!("{kind}.fmap"));
    assert!(std::fs::metadata(saved).unwrap().len() > 0);
    let png = scratch.w(&format!("{kind}.png"));
    let (width, height) = crate::decode_png(&png);
    assert!(width > 0 && height > 0);
    told
}

#[test]
fn a_world_agent_runs_the_transcript_in_the_guide() {
    replay("world");
}
#[test]
fn a_city_agent_runs_the_transcript_in_the_guide() {
    let told = replay("city");
    let seeds: Vec<&Value> = told.iter().filter(|(tool, _)| tool == "houses-row").map(|(_, r)| &r["seed"]).collect();
    assert!(seeds.len() == 2 && seeds[0].is_u64() && seeds[0] == seeds[1], "the row goes on with its seed, as the guide says: {seeds:?}");
}
#[test]
fn a_battle_agent_runs_the_transcript_in_the_guide() {
    replay("battle");
}
