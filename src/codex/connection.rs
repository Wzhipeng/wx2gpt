//! Bounded JSON-lines connection to one app-server child.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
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
const EVENT_BUFFER: usize = 256;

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
    stdin: Mutex<ChildStdin>,
    pending: Mutex<HashMap<u64, SyncSender<Reply>>>,
    closed: AtomicBool,
}

/// One `codex app-server --stdio` child. Thread-safe: calls may be issued
/// from several threads; responses are matched by numeric id.
pub struct Connection {
    child: Mutex<Child>,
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
        let shared = Arc::new(Shared {
            stdin: Mutex::new(stdin),
            pending: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        });
        let (etx, erx) = mpsc::sync_channel(EVENT_BUFFER);
        let reader_shared = shared.clone();
        let etx = forward_events.then_some(etx);
        thread::spawn(move || read_loop(stdout, reader_shared, etx));
        let conn = Arc::new(Connection {
            child: Mutex::new(child),
            shared,
            next_id: AtomicU64::new(1),
            events: Mutex::new(erx),
        });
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
        let mut child = lock(&self.child);
        let _ = child.kill();
        let _ = child.wait();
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

/// Notifications worth buffering: agent message items and turn completion.
fn forwardable(method: &str, msg: &Value) -> bool {
    method == "turn/completed"
        || (method == "item/completed"
            && msg.pointer("/params/item/type").and_then(Value::as_str) == Some("agentMessage"))
}

fn read_loop(stdout: ChildStdout, shared: Arc<Shared>, events: Option<SyncSender<Value>>) {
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
        let Ok(mut msg) = serde_json::from_slice::<Value>(&buf) else {
            break;
        };
        if let Some(method) = msg.get("method").and_then(Value::as_str).map(str::to_owned) {
            if let Some(id) = msg.get("id") {
                // Server-initiated request (tool, approval, ...): always refused.
                let refusal = json!({
                    "id": id,
                    "error": { "code": -32601, "message": "not supported by wx2gpt" }
                });
                if write_line(&shared, &refusal).is_err() {
                    break;
                }
            } else if let Some(events) = events.as_ref().filter(|_| forwardable(&method, &msg)) {
                if events.try_send(msg).is_err() {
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
            let reply = match msg.get_mut("result") {
                Some(r) => Ok(r.take()),
                None => Err(CallError::Rpc),
            };
            let _ = tx.try_send(reply);
        }
    }
    shared.closed.store(true, Ordering::SeqCst);
    lock(&shared.pending).clear();
}
