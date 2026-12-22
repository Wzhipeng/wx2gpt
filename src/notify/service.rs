//! Worker side: an owner-only Unix socket in the private desktop directory.
//! It exists only while the worker runs with notifications on. There is no
//! network listener. Each request is re-filtered here, the opt-in and
//! binding are rechecked, then duplicate and rate limits apply before a
//! single, never retried send to the paired owner.

use std::fs::{self, Permissions};
use std::io::{BufReader, ErrorKind, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use super::limits::{Limiter, Policy, Verdict};
use super::message::{self, Kind, Reject};
use crate::gateway::PhoneLanguage;
use crate::platform::ipc::read_complete_line;
use crate::platform::local_time::LocalTime;
use crate::platform::{self, lock, private_fs};
use crate::wechat::Delivery;

pub const SOCKET_NAME: &str = "notify.sock";
/// A JSON request with at most 4 KiB of text, escaped.
pub(super) const MAX_REQUEST: u64 = 32 << 10;
const MAX_CONNS: usize = 2;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Longer than one WeChat send (30 s) plus a queued one.
pub(super) const REPLY_TIMEOUT: Duration = Duration::from_secs(75);

/// Rechecks the opt-in, the binding and the saved limits before every
/// request. `None` means notifications are off.
pub trait Gate: Send + Sync {
    fn policy(&self) -> Option<Policy>;

    fn allowed(&self) -> bool {
        self.policy().is_some()
    }
}

/// Sends one text to the paired owner. Never retried.
pub trait Sender: Send + Sync {
    fn send(&self, text: &str) -> Delivery;
    fn alert(&self, text: &str) -> Delivery {
        self.send(text)
    }
}

impl Sender for crate::wechat::Client {
    fn send(&self, text: &str) -> Delivery {
        self.send_notification(text)
    }
}

pub struct Service {
    gate: Arc<dyn Gate>,
    sender: Arc<dyn Sender>,
    lang: PhoneLanguage,
    limiter: Mutex<Limiter>,
}

fn error(code: &str) -> Value {
    json!({ "ok": false, "error": code })
}

impl Service {
    pub fn new(gate: Arc<dyn Gate>, sender: Arc<dyn Sender>, lang: PhoneLanguage) -> Service {
        Service {
            gate,
            sender,
            lang,
            limiter: Mutex::new(Limiter::default()),
        }
    }

    /// `{"op":"check"}` or
    /// `{"op":"send","source":null|"Label","kind":"info|alert|recovered","text":"…"}`.
    /// Extra keys are rejected. Responses carry only fixed codes.
    pub fn handle(&self, line: &[u8], now: u64) -> Value {
        let Ok(Value::Object(req)) = serde_json::from_slice::<Value>(line) else {
            return error("bad_request");
        };
        match req.get("op").and_then(Value::as_str) {
            Some("check") if req.len() == 1 => {
                if self.gate.allowed() {
                    json!({ "ok": true })
                } else {
                    error("off")
                }
            }
            Some("send") if req.len() == 4 => {
                let source = match req.get("source") {
                    Some(Value::Null) => None,
                    Some(Value::String(s)) => Some(s.as_str()),
                    _ => return error("bad_request"),
                };
                let kind = req
                    .get("kind")
                    .and_then(Value::as_str)
                    .and_then(Kind::from_code);
                let (Some(kind), Some(text)) = (kind, req.get("text").and_then(Value::as_str))
                else {
                    return error("bad_request");
                };
                self.send(source, kind, text, now)
            }
            _ => error("bad_request"),
        }
    }

    fn send(&self, source: Option<&str>, kind: Kind, text: &str, now: u64) -> Value {
        let notice = match message::prepare(source, text.as_bytes()) {
            Ok(notice) => notice,
            Err(reject) => return error(reject.code()),
        };
        // One send at a time, so limits hold for concurrent callers.
        let mut limiter = lock(&self.limiter);
        let Some(policy) = self.gate.policy() else {
            return error("off");
        };
        if kind != Kind::Alert && policy.quiet_at(LocalTime::at(now / 1000).map(|t| t.minute)) {
            return error(Verdict::Quiet.code());
        }
        let digest = digest(kind, &notice);
        match limiter.check(&digest, now, policy.hourly_cap) {
            Verdict::Allow => {}
            other => return error(other.code()),
        }
        let repeats = limiter.take_repeats(&digest);
        let message = notice.render(kind, self.lang, repeats);
        let delivery = if kind == Kind::Alert {
            self.sender.alert(&message)
        } else {
            self.sender.send(&message)
        };
        let blocks_repeat = delivery != Delivery::Failed;
        limiter.record(blocks_repeat.then_some(digest), now);
        match delivery {
            Delivery::Confirmed => json!({ "ok": true, "delivery": "accepted" }),
            Delivery::Uncertain => json!({ "ok": true, "delivery": "unknown" }),
            Delivery::Failed => error("failed"),
        }
    }
}

/// Identity of a notification for duplicates: kind, source and body.
fn digest(kind: Kind, notice: &message::Notice) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(kind.code().as_bytes());
    h.update([0]);
    h.update(notice.source.as_deref().unwrap_or_default().as_bytes());
    h.update([0]);
    h.update(notice.body.join("\n").as_bytes());
    h.finalize().into()
}

/// Removes the socket file when the worker stops.
pub struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Slot(Arc<AtomicUsize>);

impl Slot {
    fn acquire(active: &Arc<AtomicUsize>) -> Option<Slot> {
        active
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < MAX_CONNS).then_some(n + 1)
            })
            .ok()
            .map(|_| Slot(active.clone()))
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Starts the owner-only listener at `dir/notify.sock`.
pub fn serve(dir: &Path, service: Arc<Service>) -> Result<SocketGuard, &'static str> {
    private_fs::check_private_dir(dir)?;
    let path = dir.join(SOCKET_NAME);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_socket() && m.uid() == private_fs::uid() => {
            fs::remove_file(&path).map_err(|_| "could not remove a stale notification socket")?;
        }
        Ok(_) => return Err("unexpected file at the notification socket path"),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("notification socket path unavailable"),
    }
    let listener =
        UnixListener::bind(&path).map_err(|_| "could not create the notification socket")?;
    let guard = SocketGuard(path.clone());
    fs::set_permissions(&path, Permissions::from_mode(0o600))
        .map_err(|_| "could not restrict the notification socket")?;
    let uid = private_fs::uid();
    let active = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if private_fs::peer_uid(&stream) != Some(uid) {
                continue;
            }
            let Some(slot) = Slot::acquire(&active) else {
                let _ = (&stream).write_all(b"{\"ok\":false,\"error\":\"busy\"}\n");
                continue;
            };
            let service = service.clone();
            thread::spawn(move || {
                let _slot = slot;
                answer(&service, &stream);
            });
        }
    });
    Ok(guard)
}

fn answer(service: &Service, stream: &UnixStream) {
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let Some(line) = read_complete_line(&mut BufReader::new(stream), MAX_REQUEST) else {
        return;
    };
    let resp = service.handle(&line, platform::now_ms());
    let mut out = serde_json::to_vec(&resp).unwrap_or_default();
    out.push(b'\n');
    let _ = (&*stream).write_all(&out);
}

/// Client side: one request to the worker, only over a socket owned by this
/// user with a same-user peer. Errors before the request was written mean
/// nothing was sent; anything after that is `Unknown`.
pub(super) fn request(path: &Path, req: &Value) -> Result<Value, Failure> {
    let meta = fs::symlink_metadata(path).map_err(|_| Failure::NotRunning)?;
    let uid = private_fs::uid();
    if !meta.file_type().is_socket() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
        return Err(Failure::Unsafe);
    }
    let stream = UnixStream::connect(path).map_err(|_| Failure::NotRunning)?;
    if private_fs::peer_uid(&stream) != Some(uid) {
        return Err(Failure::Unsafe);
    }
    let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
    let _ = stream.set_write_timeout(Some(READ_TIMEOUT));
    let mut line = serde_json::to_vec(req).map_err(|_| Failure::NotSent)?;
    line.push(b'\n');
    (&stream).write_all(&line).map_err(|_| Failure::Unknown)?;
    let resp = read_complete_line(&mut BufReader::new(&stream), 4 << 10).ok_or(Failure::Unknown)?;
    match serde_json::from_slice(&resp) {
        Ok(Value::Object(map)) => Ok(Value::Object(map)),
        _ => Err(Failure::Unknown),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Failure {
    /// No socket or nobody listening: wx2gpt is not running.
    NotRunning,
    /// The socket is not owned by this user or is too open.
    Unsafe,
    /// Nothing was written.
    NotSent,
    /// The request was written but no valid answer arrived: a send may
    /// have happened.
    Unknown,
}

/// Maps a server rejection code back to the local filter result.
pub(super) fn reject_of(code: &str) -> Option<Reject> {
    Reject::from_code(code)
}
