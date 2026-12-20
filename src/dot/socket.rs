use std::fs::{self, Permissions};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use crate::platform;
use crate::platform::private_fs;

use super::requests::{Hub, ReplyError, Sink, MAX_TEXT};

pub const SOCKET_NAME: &str = "dot.sock";

const MAX_SOCKET_CONNS: usize = 4;
const MAX_SOCKET_LINE: u64 = 16 << 10;

const SOCKET_TIMEOUT: Duration = Duration::from_secs(45);

fn sock_err(code: &str) -> Value {
    json!({ "ok": false, "error": code })
}

/// Gateway side of the socket protocol: `{"op":"next"}` or
/// `{"op":"reply","id":..,"text":..}`. Extra keys are rejected.
pub fn handle_socket_request(hub: &Hub, sink: &dyn Sink, line: &[u8], now: u64) -> Value {
    let Ok(Value::Object(req)) = serde_json::from_slice::<Value>(line) else {
        return sock_err("bad_request");
    };
    match req.get("op").and_then(Value::as_str) {
        Some("next") if req.len() == 1 => match hub.next(now) {
            Some((id, text)) => json!({ "ok": true, "request": { "id": id, "text": text } }),
            None => json!({ "ok": true, "request": null }),
        },
        Some("reply") if req.len() == 3 => {
            let (Some(id), Some(text)) = (
                req.get("id").and_then(Value::as_str),
                req.get("text").and_then(Value::as_str),
            ) else {
                return sock_err("bad_request");
            };
            if text.trim().is_empty() || text.len() > MAX_TEXT {
                return sock_err("bad_text");
            }
            match hub.take_for_reply(id, now) {
                Ok(context) => {
                    let d = sink.deliver(&context, text);
                    json!({ "ok": true, "delivery": d.label() })
                }
                Err(ReplyError::NotFetched) => sock_err("not_fetched"),
                Err(ReplyError::Unknown) => sock_err("unknown_or_expired"),
            }
        }
        _ => sock_err("bad_request"),
    }
}

/// One of at most `MAX_SOCKET_CONNS` concurrent socket workers.
struct ConnSlot(Arc<AtomicUsize>);

impl ConnSlot {
    fn acquire(active: &Arc<AtomicUsize>) -> Option<ConnSlot> {
        active
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < MAX_SOCKET_CONNS).then_some(n + 1)
            })
            .ok()
            .map(|_| ConnSlot(active.clone()))
    }
}

impl Drop for ConnSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Removes the socket file when the gateway stops.
pub struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub(super) fn read_bounded_line(reader: &mut impl BufRead, max: u64) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let n = reader.take(max + 1).read_until(b'\n', &mut line).ok()?;
    (n > 0 && line.len() as u64 <= max).then_some(line)
}

/// Starts the owner-only socket listener inside the private config dir.
pub fn serve(dir: &Path, hub: Arc<Hub>, sink: Arc<dyn Sink>) -> Result<SocketGuard, String> {
    private_fs::check_private_dir(dir).map_err(str::to_owned)?;
    let path = dir.join(SOCKET_NAME);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_socket() && m.uid() == private_fs::uid() => {
            fs::remove_file(&path).map_err(|_| "could not remove stale Dot socket".to_owned())?;
        }
        Ok(_) => return Err("unexpected file at the Dot socket path".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("Dot socket path unavailable".into()),
    }
    let listener =
        UnixListener::bind(&path).map_err(|_| "could not create the Dot socket".to_owned())?;
    let guard = SocketGuard(path.clone());
    fs::set_permissions(&path, Permissions::from_mode(0o600))
        .map_err(|_| "could not restrict the Dot socket".to_owned())?;
    let uid = private_fs::uid();
    let active = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if private_fs::peer_uid(&stream) != Some(uid) {
                continue;
            }
            let Some(slot) = ConnSlot::acquire(&active) else {
                // Over the fixed cap: refuse without spawning a worker.
                let _ = (&stream).write_all(b"{\"ok\":false,\"error\":\"busy\"}\n");
                continue;
            };
            let hub = hub.clone();
            let sink = sink.clone();
            thread::spawn(move || {
                let _slot = slot;
                let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
                let Some(line) = read_bounded_line(&mut BufReader::new(&stream), MAX_SOCKET_LINE)
                else {
                    return;
                };
                let resp = handle_socket_request(&hub, sink.as_ref(), &line, platform::now_ms());
                let mut out = serde_json::to_vec(&resp).unwrap_or_default();
                out.push(b'\n');
                let _ = (&stream).write_all(&out);
            });
        }
    });
    Ok(guard)
}

pub(super) fn gateway_request(path: &Path, req: &Value) -> Result<Value, &'static str> {
    let meta =
        fs::symlink_metadata(path).map_err(|_| "wx2gpt gateway is not running with Dot enabled")?;
    let uid = private_fs::uid();
    if !meta.file_type().is_socket() || meta.uid() != uid {
        return Err("unsafe Dot socket");
    }
    let stream =
        UnixStream::connect(path).map_err(|_| "wx2gpt gateway is not running with Dot enabled")?;
    if private_fs::peer_uid(&stream) != Some(uid) {
        return Err("unsafe Dot socket peer");
    }
    let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
    let mut line = serde_json::to_vec(req).map_err(|_| "encode failed")?;
    line.push(b'\n');
    (&stream)
        .write_all(&line)
        .map_err(|_| "gateway request failed")?;
    let resp = read_bounded_line(&mut BufReader::new(&stream), MAX_SOCKET_LINE)
        .ok_or("gateway response unavailable")?;
    serde_json::from_slice(&resp).map_err(|_| "invalid gateway response")
}
