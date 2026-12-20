use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::{CallError, CALL_TIMEOUT, CODEX_BIN, MAX_LINE};

pub(super) struct App {
    child: Child,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    next_id: u64,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl App {
    pub(super) fn spawn() -> Option<App> {
        let mut child = Command::new(CODEX_BIN)
            .args(["app-server", "--stdio"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        let (tx, rx) = mpsc::sync_channel(256);
        thread::spawn(move || read_lines(stdout, tx));
        Some(App {
            child,
            stdin,
            rx,
            next_id: 1,
        })
    }

    fn send(&mut self, msg: &Value) -> Result<(), CallError> {
        let mut line = serde_json::to_vec(msg).map_err(|_| CallError::Closed)?;
        line.push(b'\n');
        self.stdin
            .write_all(&line)
            .and_then(|_| self.stdin.flush())
            .map_err(|_| CallError::Closed)
    }

    /// Ignores notifications and refuses every server-initiated request.
    fn handle_unsolicited(&mut self, msg: &Value) -> Result<(), CallError> {
        if msg.get("method").is_some() {
            if let Some(id) = msg.get("id") {
                let refusal = json!({
                    "id": id,
                    "error": { "code": -32601, "message": "refused by wx2gpt probe" }
                });
                self.send(&refusal)?;
            }
        }
        Ok(())
    }

    pub(super) fn call(&mut self, method: &str, params: Value) -> Result<Value, CallError> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({ "id": id, "method": method, "params": params }))?;
        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut msg = match self.rx.recv_timeout(left) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => return Err(CallError::Timeout),
                Err(RecvTimeoutError::Disconnected) => return Err(CallError::Closed),
            };
            if msg.get("method").is_some() {
                self.handle_unsolicited(&msg)?;
                continue;
            }
            if msg.get("id").and_then(Value::as_u64) != Some(id) {
                continue;
            }
            return match msg.get_mut("result") {
                Some(r) => Ok(r.take()),
                None => Err(CallError::Rpc),
            };
        }
    }

    pub(super) fn pump(&mut self, dur: Duration) -> Result<(), CallError> {
        let deadline = Instant::now() + dur;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            match self.rx.recv_timeout(left) {
                Ok(msg) => self.handle_unsolicited(&msg)?,
                Err(RecvTimeoutError::Timeout) => return Ok(()),
                Err(RecvTimeoutError::Disconnected) => return Err(CallError::Closed),
            }
        }
    }

    pub(super) fn initialize(&mut self) -> bool {
        let params = json!({
            "clientInfo": { "name": "wx2gpt_probe", "version": "0.1.0" },
            "capabilities": { "experimentalApi": true }
        });
        matches!(self.call("initialize", params), Ok(Value::Object(_)))
            && self.send(&json!({ "method": "initialized" })).is_ok()
    }
}

fn read_lines(stdout: ChildStdout, tx: SyncSender<Value>) {
    let mut reader = BufReader::new(stdout);
    loop {
        let mut buf = Vec::new();
        match (&mut reader)
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut buf)
        {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        if buf.len() > MAX_LINE {
            return;
        }
        if buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<Value>(&buf) else {
            return;
        };
        if tx.send(v).is_err() {
            return;
        }
    }
}
