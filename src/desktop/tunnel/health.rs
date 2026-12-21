//! The helper's own health report, read over its private Unix socket: no
//! TCP listener, no proxy, no redirects, a bounded answer.
//!
//! `/readyz` answers "ready" even while every poll is refused, so it is not
//! used. The detailed report's `control-plane` component tells whether the
//! cloud accepted the key and the tunnel.

use std::io::{Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

const MAX_ANSWER: u64 = 512 * 1024;
const TIMEOUT: Duration = Duration::from_secs(2);

/// What the cloud side of the tunnel looks like from this Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cloud {
    /// The helper is starting or has not reached the cloud yet.
    #[default]
    Starting,
    /// The control plane accepted the key and the tunnel: polling.
    Connected,
    /// The key was refused (401).
    KeyRejected,
    /// The key has no permission for this tunnel (403).
    NoPermission,
    /// No such tunnel for this key's workspace (404).
    TunnelNotFound,
    /// The cloud could not be reached or answered with an error.
    Unreachable,
}

/// Reads the classification from a detailed health report.
pub fn classify(report: &Value) -> Cloud {
    let Some(plane) = report.pointer("/components/control-plane") else {
        return Cloud::Starting;
    };
    let status = plane.get("status").and_then(Value::as_str).unwrap_or("");
    let details = plane.get("details");
    let succeeded = details
        .and_then(|d| d.get("last_success"))
        .is_some_and(|s| s.as_str().is_some_and(|s| !s.is_empty()));
    let failures = details
        .and_then(|d| d.get("consecutive_failures"))
        .and_then(Value::as_u64)
        .unwrap_or(0);
    if status == "ok" && succeeded && failures == 0 {
        return Cloud::Connected;
    }
    match details
        .and_then(|d| d.get("http_status"))
        .and_then(Value::as_u64)
    {
        Some(401) => Cloud::KeyRejected,
        Some(403) => Cloud::NoPermission,
        Some(404) => Cloud::TunnelNotFound,
        _ if failures > 0 || status == "degraded" || status == "failed" => Cloud::Unreachable,
        _ => Cloud::Starting,
    }
}

/// The state after one more look: what was seen, or, with no answer, never
/// an earlier success.
pub fn after(before: Cloud, seen: Option<Cloud>) -> Cloud {
    match seen {
        Some(cloud) => cloud,
        None if before == Cloud::Starting => Cloud::Starting,
        None => Cloud::Unreachable,
    }
}

/// The JSON body of a complete `HTTP/1.x 200` answer.
fn body_of(answer: &[u8]) -> Option<Value> {
    let split = answer.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&answer[..split]).ok()?;
    let status = head.lines().next()?;
    let mut parts = status.split(' ');
    let version = parts.next()?;
    if !version.starts_with("HTTP/1.") || parts.next()? != "200" {
        return None;
    }
    serde_json::from_slice(&answer[split + 4..]).ok()
}

/// Asks the helper at `socket` for its detailed report. The socket must be
/// this user's, in a folder only this user can open.
pub fn fetch(socket: &Path) -> Option<Value> {
    let uid = unsafe { libc::getuid() };
    let dir = std::fs::symlink_metadata(socket.parent()?).ok()?;
    let sock = std::fs::symlink_metadata(socket).ok()?;
    if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o077 != 0 {
        return None;
    }
    if !sock.file_type().is_socket() || sock.uid() != uid {
        return None;
    }
    let mut stream = UnixStream::connect(socket).ok()?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;
    stream
        .write_all(b"GET /health?details=true HTTP/1.0\r\nHost: localhost\r\n\r\n")
        .ok()?;
    let mut answer = Vec::new();
    stream.take(MAX_ANSWER + 1).read_to_end(&mut answer).ok()?;
    if answer.len() as u64 > MAX_ANSWER {
        return None;
    }
    body_of(&answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    fn plane(v: Value) -> Value {
        json!({ "ready": true, "components": { "control-plane": v } })
    }

    #[test]
    fn readiness_comes_from_the_control_plane_not_readyz() {
        let ok = plane(json!({"status": "ok", "state": "polling",
            "details": {"last_success": "2026-01-01T00:00:00Z", "consecutive_failures": 0}}));
        assert_eq!(classify(&ok), Cloud::Connected);
        for (code, cloud) in [
            (401, Cloud::KeyRejected),
            (403, Cloud::NoPermission),
            (404, Cloud::TunnelNotFound),
            (500, Cloud::Unreachable),
        ] {
            let refused = plane(json!({"status": "degraded", "state": "backoff",
                "details": {"consecutive_failures": 6, "http_status": code}}));
            assert_eq!(classify(&refused), cloud, "{code}");
        }
        // "ready" overall but never accepted: not connected.
        let fresh = plane(json!({"status": "unknown", "details": {}}));
        assert_eq!(classify(&fresh), Cloud::Starting);
        assert_eq!(classify(&json!({"ready": true})), Cloud::Starting);
        let offline = plane(json!({"status": "degraded", "details": {"consecutive_failures": 3}}));
        assert_eq!(classify(&offline), Cloud::Unreachable);
        // A success earlier, failing now: not connected.
        let lapsed = plane(json!({"status": "degraded", "details":
            {"last_success": "2026-01-01T00:00:00Z", "consecutive_failures": 2, "http_status": 401}}));
        assert_eq!(classify(&lapsed), Cloud::KeyRejected);
    }

    #[test]
    fn a_missing_answer_never_keeps_an_old_success() {
        assert_eq!(after(Cloud::Connected, None), Cloud::Unreachable);
        assert_eq!(after(Cloud::KeyRejected, None), Cloud::Unreachable);
        assert_eq!(after(Cloud::Starting, None), Cloud::Starting);
        assert_eq!(
            after(Cloud::Unreachable, Some(Cloud::Connected)),
            Cloud::Connected
        );
    }

    #[test]
    fn only_a_complete_200_answer_counts() {
        let good = b"HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{\"live\":true}";
        assert_eq!(body_of(good), Some(json!({"live": true})));
        assert_eq!(
            body_of(b"HTTP/1.1 302 Found\r\nLocation: x\r\n\r\n{}"),
            None
        );
        assert_eq!(body_of(b"HTTP/1.1 200 OK\r\n\r\n{\"live\":"), None);
        assert_eq!(body_of(b"{\"live\":true}"), None);
    }

    #[test]
    fn the_report_is_read_from_a_private_socket_only() {
        let dir = std::env::temp_dir().join(format!("wx2gpt-h-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        let socket = dir.join("h.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..1 {
                let (mut s, _) = listener.accept().unwrap();
                let mut request = [0u8; 256];
                let n = s.read(&mut request).unwrap();
                assert!(request[..n].starts_with(b"GET /health?details=true HTTP/1.0\r\n"));
                s.write_all(b"HTTP/1.0 200 OK\r\n\r\n{\"components\":{}}")
                    .unwrap();
            }
        });
        assert_eq!(fetch(&socket), Some(json!({"components": {}})));
        server.join().unwrap();
        // A folder others can open is refused before connecting.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(fetch(&socket), None);
        assert_eq!(fetch(&dir.join("absent.sock")), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
