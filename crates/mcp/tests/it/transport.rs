//! Exercise reader admission and cancellation through the public stdio entry point.
use super::*;
use std::io::{BufRead, Cursor, Read, Write};
use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
use std::time::Duration;

struct Roots(bool, bool);
impl io::Authority for Roots {
    fn describe(&self) -> AuthorityKind {
        AuthorityKind::Confined { read_roots: if self.0 { vec!["/in".into()] } else { vec![] }, write_roots: if self.1 { vec!["/out".into()] } else { vec![] } }
    }
    fn open_read(&self, p: &PathRequest) -> Result<Box<dyn Source>, IoRefusal> {
        Confined.open_read(p)
    }
    fn replace_target(&self, p: &PathRequest) -> Result<ReplaceTarget, IoRefusal> {
        Confined.replace_target(p)
    }
}

pub(super) fn setup(files: Arc<dyn io::Authority>) -> Setup {
    let stamp = Stamp::new("fantasymapcraft-test", 0, 0).unwrap();
    Setup {
        files,
        recovery: Box::new(|_| Err(IoRefusal::new(RefusalKind::Denied, "test recovery unavailable"))),
        durable: DurableOptions::new(stamp.clone(), Arc::new(Still)),
        stamp,
        nonce: [3; 16],
        version: "test",
        reopen: None,
        packs: Vec::new(),
    }
}

#[test]
fn confined_authorities_need_both_read_and_write_roots() {
    for (read, write) in [(true, true), (false, true), (true, false), (false, false)] {
        let result = McpServer::new(setup(Arc::new(Roots(read, write))), sync_channel(256).0);
        assert_eq!(result.is_ok(), read && write, "read roots: {read}, write roots: {write}");
    }
}

fn call(id: &str, name: &str) -> String {
    format!("{}\n", json!({"jsonrpc":"2.0", "id":id, "method":"tools/call", "params":{"name":name, "arguments":{}}}))
}
fn cancel(id: &str) -> String {
    format!("{}\n", json!({"jsonrpc":"2.0", "method":"notifications/cancelled", "params":{"requestId":id}}))
}

// The first call completes. The next call blocks in its recovery-folder callback while the
// reader admits the tail and processes cancels. EOF releases that callback. No timing races:
// the reader waits for each callback before supplying its next segment.
struct Input {
    current: Cursor<Vec<u8>>,
    next: std::collections::VecDeque<Vec<u8>>,
    entered: Receiver<()>,
    /// Met by the callback, which waits for it.
    release: Option<Receiver<()>>,
}
impl Read for Input {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let bytes = self.fill_buf()?;
        let n = bytes.len().min(out.len());
        out[..n].copy_from_slice(&bytes[..n]);
        self.consume(n);
        Ok(n)
    }
}
impl BufRead for Input {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        if self.current.position() as usize == self.current.get_ref().len() {
            if let Some(next) = self.next.pop_front() {
                self.entered.recv_timeout(Duration::from_secs(30)).unwrap();
                self.current = Cursor::new(next);
            } else if let Some(release) = self.release.take() {
                release.recv_timeout(Duration::from_secs(30)).unwrap();
            }
        }
        self.current.fill_buf()
    }
    fn consume(&mut self, n: usize) {
        self.current.consume(n);
    }
}
#[derive(Clone)]
pub(crate) struct Output(pub Sender<Vec<u8>>);
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.send(bytes.to_vec()).unwrap();
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn queued(tail: String) -> Vec<Value> {
    let (entered, wait) = channel();
    let (released, release) = sync_channel(0);
    let mut setup = setup(Arc::new(Confined));
    let count = std::sync::atomic::AtomicUsize::new(0);
    setup.recovery = Box::new(move |_| {
        let n = count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if n < 2 {
            entered.send(()).unwrap();
        }
        if n == 1 {
            released.send(()).unwrap();
        }
        Err(IoRefusal::new(RefusalKind::Denied, "test recovery unavailable"))
    });
    let initial = format!(
        "{}\n{}\n{}\n",
        json!({"jsonrpc":"2.0", "id":"init", "method":"initialize", "params":{"protocolVersion":"2025-06-18", "capabilities":{}, "clientInfo":{"name":"test", "version":"test"}}}),
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0", "id":"reuse", "method":"tools/call", "params":{"name":"map-new", "arguments":{"kind":"world"}}})
    );
    let input = Input {
        current: Cursor::new(initial.into_bytes()),
        next: [call("blocking", "map-describe").into_bytes(), tail.into_bytes()].into(),
        entered: wait,
        release: Some(release),
    };
    let (written, chunks) = channel();
    let output = Output(written);
    fantasymapcraft_mcp::serve(setup, input, output.clone()).unwrap();
    let bytes: Vec<u8> = chunks.try_iter().flatten().collect();
    String::from_utf8_lossy(&bytes).lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[test]
fn near_limit_lines_are_refused_by_queued_bytes_before_the_request_count() {
    let mut tail = String::new();
    for id in ["first", "second", "third"] {
        let line = call(id, "map-describe");
        let padded = format!("{}{}", " ".repeat(fantasymapcraft_mcp::MAX_LINE - line.len() - 1), line);
        assert!(padded.len() < fantasymapcraft_mcp::MAX_LINE);
        tail.push_str(&padded);
    }
    let replies = queued(tail);
    for id in ["first", "second"] {
        let reply = replies.iter().find(|r| r["id"] == id).unwrap();
        assert!(reply.get("error").is_none(), "admitted: {reply}");
        assert!(!body(&reply["result"]).1, "{reply}");
    }
    let third = replies.iter().find(|r| r["id"] == "third").unwrap();
    assert!(third["error"]["message"].as_str().is_some_and(|m| m.contains("request bytes")), "byte bound, not count bound: {third}");
}

#[test]
fn second_call_cancellation_ignores_unknown_ids_and_prunes_finished_calls() {
    // Reuse a completed request id: its old token must have been pruned, or the cancel would
    // reach that dead token instead of the second waiting call. Unknown ids affect neither call.
    let replies = queued(format!("{}{}{}{}", call("first", "map-describe"), call("reuse", "map-describe"), cancel("unknown"), cancel("reuse")));
    let first = replies.iter().find(|r| r["id"] == "first").unwrap();
    assert!(!body(&first["result"]).1, "unknown and second-call cancels leave the first alone: {first}");
    let second = replies.iter().rfind(|r| r["id"] == "reuse").unwrap();
    let (answer, failed) = body(&second["result"]);
    assert!(failed && answer["error"].as_str().unwrap().to_lowercase().contains("cancel"), "the second waiting call is cancelled: {answer}");
}
