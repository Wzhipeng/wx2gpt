//! Bounded JSON-lines connection to one app-server child.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::platform::child_process::minimal_env;
use crate::platform::lock;

pub const CODEX_BIN: &str = "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex";
pub const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_LINE: usize = 32 << 20;
const EVENT_BUFFER: usize = 32;
const MAX_ANSWER_BYTES: usize = 128 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallError {
    /// Explicit JSON-RPC error from the server.
    Rpc,
    /// No response in time; the outcome is unknown.
    Timeout,
    /// The child exited or the pipe broke.
    Closed,
}

pub type Reply = Result<Value, CallError>;

struct Shared {
    stdin: Mutex<Box<dyn Write + Send>>,
    pending: Mutex<HashMap<u64, SyncSender<Reply>>>,
    /// Server requests held for an answer, by their JSON id; each is
    /// answered at most once.
    held: Mutex<HashSet<String>>,
    closed: AtomicBool,
}

/// What a connection passes on besides call replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Events {
    /// Nothing; every server request is refused.
    None,
    /// Turn and final-answer events for `next_event`.
    Forward,
    /// As `Forward`, and command approvals of the running turn are held
    /// and forwarded instead of refused, to be answered with
    /// [`Connection::answer`].
    ForwardHoldingApprovals,
}

/// One `codex app-server --stdio` child. Thread-safe: calls may be issued
/// from several threads; responses are matched by numeric id.
pub struct Connection {
    child: Mutex<Option<Child>>,
    shared: Arc<Shared>,
    next_id: AtomicU64,
    events: Mutex<Receiver<Value>>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.kill();
    }
}

impl Connection {
    /// Spawns the fixed bundled binary (no shell, stderr discarded, minimal
    /// environment) and initializes it. With `forward_events`, agent-message
    /// and turn-completion notifications are buffered for `next_event`; a full
    /// buffer closes the link rather than silently dropping a completion.
    pub fn spawn(forward_events: bool) -> Result<Arc<Connection>, &'static str> {
        Self::spawn_with(if forward_events {
            Events::Forward
        } else {
            Events::None
        })
    }

    pub fn spawn_with(events: Events) -> Result<Arc<Connection>, &'static str> {
        let mut cmd = Command::new(CODEX_BIN);
        cmd.args(["app-server", "--stdio"]);
        minimal_env(&mut cmd);
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Codex app-server unavailable")?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Codex app-server unavailable");
        };
        let conn = Self::over(Box::new(stdin), stdout, Some(child), events);
        let params = json!({
            "clientInfo": { "name": "wx2gpt", "version": env!("CARGO_PKG_VERSION") },
            "capabilities": { "experimentalApi": true }
        });
        let init = conn.call("initialize", params, CALL_TIMEOUT);
        if !matches!(init, Ok(Value::Object(_)))
            || write_line(&conn.shared, &json!({ "method": "initialized" })).is_err()
        {
            conn.kill();
            return Err("Codex app-server did not initialize");
        }
        Ok(conn)
    }

    /// A connection over any line stream; the reader runs on its own thread.
    fn over(
        writer: Box<dyn Write + Send>,
        reader: impl Read + Send + 'static,
        child: Option<Child>,
        events: Events,
    ) -> Arc<Connection> {
        let shared = Arc::new(Shared {
            stdin: Mutex::new(writer),
            pending: Mutex::new(HashMap::new()),
            held: Mutex::new(HashSet::new()),
            closed: AtomicBool::new(false),
        });
        let (etx, erx) = mpsc::sync_channel(EVENT_BUFFER);
        let reader_shared = shared.clone();
        let hold = events == Events::ForwardHoldingApprovals;
        let etx = (events != Events::None).then_some(etx);
        thread::spawn(move || read_loop(reader, reader_shared, etx, hold));
        Arc::new(Connection {
            child: Mutex::new(child),
            shared,
            next_id: AtomicU64::new(1),
            events: Mutex::new(erx),
        })
    }

    /// A connection to a fake app-server for tests elsewhere: returns the
    /// stream the connection's writes arrive on and the one whose lines it
    /// reads.
    #[cfg(test)]
    pub fn fake(
        events: Events,
    ) -> (
        Arc<Connection>,
        std::os::unix::net::UnixStream,
        std::os::unix::net::UnixStream,
    ) {
        use std::os::unix::net::UnixStream;
        let (client_w, server_r) = UnixStream::pair().expect("socket pair");
        let (client_r, server_w) = UnixStream::pair().expect("socket pair");
        let conn = Connection::over(Box::new(client_w), client_r, None, events);
        (conn, server_r, server_w)
    }

    /// Answers a held server request once. Fails if it was not held, was
    /// already answered, or the link is closed.
    pub fn answer(&self, request_id: &Value, result: Value) -> Result<(), CallError> {
        if !lock(&self.shared.held).remove(&request_id.to_string()) {
            return Err(CallError::Rpc);
        }
        if self.is_closed() {
            return Err(CallError::Closed);
        }
        write_line(&self.shared, &json!({ "id": request_id, "result": result }))
    }

    /// Refuses a held server request as unsupported, once.
    pub fn refuse(&self, request_id: &Value) -> Result<(), CallError> {
        if !lock(&self.shared.held).remove(&request_id.to_string()) {
            return Err(CallError::Rpc);
        }
        write_line(&self.shared, &unsupported(request_id))
    }

    pub fn call(&self, method: &str, params: Value, timeout: Duration) -> Reply {
        if self.is_closed() {
            return Err(CallError::Closed);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        lock(&self.shared.pending).insert(id, tx);
        let msg = json!({ "id": id, "method": method, "params": params });
        if write_line(&self.shared, &msg).is_err() {
            lock(&self.shared.pending).remove(&id);
            return Err(CallError::Closed);
        }
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.shared.pending).remove(&id);
                Err(CallError::Timeout)
            }
            Err(RecvTimeoutError::Disconnected) => Err(CallError::Closed),
        }
    }

    /// Next buffered turn/item notification (only one waiter at a time).
    pub fn next_event(&self, timeout: Duration) -> Option<Value> {
        lock(&self.events).recv_timeout(timeout).ok()
    }

    pub fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    pub fn kill(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        if let Some(child) = lock(&self.child).as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn write_line(shared: &Shared, msg: &Value) -> Result<(), CallError> {
    let mut line = serde_json::to_vec(msg).map_err(|_| CallError::Closed)?;
    line.push(b'\n');
    let mut w = lock(&shared.stdin);
    w.write_all(&line)
        .and_then(|_| w.flush())
        .map_err(|_| CallError::Closed)
}

/// Never put full turn history, tool payloads or intermediate commentary
/// into the managed queue. The tracker needs only two kinds of event.
fn managed_event(method: &str, msg: &Value) -> Option<Value> {
    let params = msg.get("params")?;
    let id = |ptr: &str| {
        params
            .pointer(ptr)?
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 128)
    };
    let thread = id("/threadId")?;
    let fields = match method {
        "turn/completed" => json!({
            "threadId": thread,
            "turn": { "id": id("/turn/id")?, "status": id("/turn/status") }
        }),
        "item/completed"
            if params.pointer("/item/type")?.as_str()? == "agentMessage"
                && params.pointer("/item/phase")?.as_str()? == "final_answer" =>
        {
            let text = params
                .pointer("/item/text")
                .and_then(Value::as_str)
                .filter(|text| !text.trim().is_empty() && text.len() <= MAX_ANSWER_BYTES);
            json!({
                "threadId": thread, "turnId": id("/turnId")?,
                "item": { "type":"agentMessage", "phase":"final_answer", "text":text }
            })
        }
        _ => return None,
    };
    Some(json!({"method": method, "params": fields}))
}

fn rpc_reply(mut msg: Value) -> Reply {
    match (msg.get("result"), msg.get("error")) {
        (Some(_), None) => Ok(msg["result"].take()),
        (None, Some(error)) if error.is_object() => Err(CallError::Rpc),
        _ => Err(CallError::Closed),
    }
}

fn unsupported(id: &Value) -> Value {
    json!({
        "id": id,
        "error": { "code": -32601, "message": "not supported by wx2gpt" }
    })
}

/// A command approval as forwarded: all of its params, so every field is
/// checked, plus its JSON-RPC id. Params that are not an object are
/// marked and declined.
fn held_approval(id: &Value, msg: &Value) -> Value {
    let mut params = msg.get("params").cloned().unwrap_or(Value::Null);
    if let Some(fields) = params.as_object_mut() {
        fields.insert("requestId".into(), id.clone());
    } else {
        params = json!({ "requestId": id, "malformed": true });
    }
    json!({ "method": super::approvals::APPROVAL_REQUEST, "params": params })
}

fn read_loop(
    stdout: impl Read,
    shared: Arc<Shared>,
    events: Option<SyncSender<Value>>,
    hold_approvals: bool,
) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut buf = Vec::new();
        match (&mut reader)
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut buf)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if buf.len() > MAX_LINE {
            break;
        }
        if buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<Value>(&buf) else {
            break;
        };
        if let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) {
            if let Some(id) = msg.get("id") {
                // A command approval may be held for the phone to answer.
                if let (Some(events), true) = (
                    &events,
                    hold_approvals && method == super::approvals::COMMAND_APPROVAL,
                ) {
                    lock(&shared.held).insert(id.to_string());
                    if events.try_send(held_approval(id, &msg)).is_err() {
                        break;
                    }
                    continue;
                }
                // Any other server request (tool, approval, ...): refused.
                if write_line(&shared, &unsupported(id)).is_err() {
                    break;
                }
                if let (Some(events), true) = (&events, super::policy::is_approval_request(&method))
                {
                    let note = json!({ "method": super::policy::APPROVAL_DECLINED, "params": {} });
                    if events.try_send(note).is_err() {
                        break;
                    }
                }
            } else if method == super::approvals::REQUEST_RESOLVED {
                // Settled by Codex: a held request can no longer be
                // answered, from this moment on.
                let id = msg
                    .pointer("/params/requestId")
                    .cloned()
                    .unwrap_or_default();
                if lock(&shared.held).remove(&id.to_string()) {
                    if let Some(events) = &events {
                        let resolved = json!({
                            "method": super::approvals::REQUEST_RESOLVED,
                            "params": { "requestId": id }
                        });
                        if events.try_send(resolved).is_err() {
                            break;
                        }
                    }
                }
            } else if let Some(events) = &events {
                let Some(event) = managed_event(&method, &msg) else {
                    continue;
                };
                if events.try_send(event).is_err() {
                    // Overflow (or no consumer): fail closed instead of losing a completion.
                    break;
                }
            }
            continue;
        }
        let Some(id) = msg.get("id").and_then(Value::as_u64) else {
            continue;
        };
        if let Some(tx) = lock(&shared.pending).remove(&id) {
            let reply = rpc_reply(msg);
            let _ = tx.try_send(reply);
        }
    }
    shared.closed.store(true, Ordering::SeqCst);
    lock(&shared.pending).clear();
    lock(&shared.held).clear();
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    #[test]
    fn ambiguous_rpc_is_never_an_acknowledgement() {
        assert_eq!(
            rpc_reply(json!({"result":{},"error":{}})),
            Err(CallError::Closed)
        );
        assert_eq!(rpc_reply(json!({"id":2})), Err(CallError::Closed));
        assert_eq!(rpc_reply(json!({"error":{"code":-1}})), Err(CallError::Rpc));
        assert_eq!(rpc_reply(json!({"result":{}})), Ok(json!({})));
    }

    /// A connection to a fake app-server over two socket pairs: what the
    /// test writes on `server_out` arrives as server messages; what the
    /// connection writes can be read from `server_in`.
    fn fake(events: Events) -> (Arc<Connection>, BufReader<UnixStream>, UnixStream) {
        let (conn, from_client, to_client) = Connection::fake(events);
        (conn, BufReader::new(from_client), to_client)
    }

    fn line(reader: &mut BufReader<UnixStream>) -> Value {
        let mut buf = String::new();
        reader.read_line(&mut buf).unwrap();
        serde_json::from_str(&buf).unwrap()
    }

    fn approval(id: u64, decisions: Value) -> String {
        format!(
            "{}\n",
            json!({
                "id": id,
                "method": "item/commandExecution/requestApproval",
                "params": {
                    "threadId": "th_1", "turnId": "tu_1", "itemId": "call_1",
                    "environmentId": "local", "command": "/bin/zsh -c 'ls'",
                    "cwd": "/work", "availableDecisions": decisions,
                    "proposedExecpolicyAmendment": ["ls"]
                }
            })
        )
    }

    #[test]
    fn held_command_approvals_are_answered_once_and_everything_else_refused() {
        let (conn, mut from_client, mut to_client) = fake(Events::ForwardHoldingApprovals);
        // Approve once.
        to_client
            .write_all(approval(7, json!(["accept", "cancel"])).as_bytes())
            .unwrap();
        let ev = conn.next_event(Duration::from_secs(5)).unwrap();
        assert_eq!(ev["method"], crate::codex::approvals::APPROVAL_REQUEST);
        assert_eq!(ev["params"]["requestId"], 7);
        let request =
            crate::codex::approvals::command_approval(&ev["params"], "th_1", "tu_1", "/work")
                .unwrap();
        conn.answer(&request.request_id, request.accept()).unwrap();
        assert_eq!(
            line(&mut from_client),
            json!({ "id": 7, "result": { "decision": "accept" } })
        );
        assert_eq!(
            conn.answer(&request.request_id, request.accept()),
            Err(CallError::Rpc),
            "single use"
        );
        // Deny.
        to_client
            .write_all(approval(8, json!(["accept", "cancel"])).as_bytes())
            .unwrap();
        let ev = conn.next_event(Duration::from_secs(5)).unwrap();
        let request =
            crate::codex::approvals::command_approval(&ev["params"], "th_1", "tu_1", "/work")
                .unwrap();
        conn.answer(&request.request_id, request.refuse()).unwrap();
        assert_eq!(
            line(&mut from_client),
            json!({ "id": 8, "result": { "decision": "cancel" } })
        );
        // Other approvals are refused at once, as before.
        let other = json!({ "id": 9, "method": "item/fileChange/requestApproval", "params": {} });
        to_client
            .write_all(format!("{other}\n").as_bytes())
            .unwrap();
        assert_eq!(line(&mut from_client)["error"]["code"], -32601);
        let ev = conn.next_event(Duration::from_secs(5)).unwrap();
        assert_eq!(ev["method"], crate::codex::APPROVAL_DECLINED);
        // An id never held cannot be answered.
        assert_eq!(conn.answer(&json!(9), json!({})), Err(CallError::Rpc));
        // Codex settles a held request itself: it cannot be answered after.
        to_client
            .write_all(approval(10, json!(["accept", "cancel"])).as_bytes())
            .unwrap();
        conn.next_event(Duration::from_secs(5)).unwrap();
        let resolved = json!({ "method": "serverRequest/resolved",
            "params": { "threadId": "th_1", "requestId": 10 } });
        to_client
            .write_all(format!("{resolved}\n").as_bytes())
            .unwrap();
        let ev = conn.next_event(Duration::from_secs(5)).unwrap();
        assert_eq!(ev["method"], "serverRequest/resolved");
        assert_eq!(conn.answer(&json!(10), json!({})), Err(CallError::Rpc));
    }

    #[test]
    fn without_holding_every_approval_is_refused() {
        let (conn, mut from_client, mut to_client) = fake(Events::Forward);
        to_client
            .write_all(approval(3, json!(["accept", "cancel"])).as_bytes())
            .unwrap();
        assert_eq!(line(&mut from_client)["error"]["code"], -32601);
        let ev = conn.next_event(Duration::from_secs(5)).unwrap();
        assert_eq!(ev["method"], crate::codex::APPROVAL_DECLINED);
        assert_eq!(conn.answer(&json!(3), json!({})), Err(CallError::Rpc));
    }

    #[test]
    fn event_buffer_only_retains_the_result_and_ids() {
        let mut item = json!({"params":{"threadId":"th","turnId":"tu","item":{
            "type":"agentMessage","phase":"commentary","text":"internal"}}});
        assert!(managed_event("item/completed", &item).is_none());
        item["params"]["item"]["phase"] = json!("final_answer");
        item["params"]["item"]["text"] = json!("x".repeat(MAX_ANSWER_BYTES + 1));
        let ev = managed_event("item/completed", &item).unwrap();
        assert!(ev["params"]["item"]["text"].is_null());
        let done = json!({"params":{"threadId":"th","turn":{"id":"tu","status":"completed",
            "items":[{"text":"internal"}]}}});
        let ev = managed_event("turn/completed", &done).unwrap();
        assert!(!ev.to_string().contains("internal"));
        assert_eq!(ev["params"]["turn"]["status"], "completed");
    }
}
