//! Desktop worker process (`wx2gpt desktop-worker`, internal) and the
//! supervisor the menu bar app uses to run it.
//!
//! The worker reads its fixed configuration from `~/.wx2gpt/desktop` and the
//! token from the Keychain; nothing sensitive passes through arguments or the
//! environment. It stops when its stdin closes, so quitting or crashing the
//! app never leaves it running. Health is reported as fixed `HEALTH <state>`
//! lines on stdout.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use crate::gateway;
use crate::platform::child_process::minimal_env;
use crate::platform::lock;

pub const WORKER_ARG: &str = "desktop-worker";
const CAFFEINATE: &str = "/usr/bin/caffeinate";
const STOP_GRACE: Duration = Duration::from_secs(4);
const MAX_HEALTH_LINE: u64 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    Stopped,
    ReadingKeychain,
    Starting,
    Online,
    Offline,
    Revoked,
    Keychain,
    Locked,
    Folder,
    /// Saved access changed while connected; Start reconnects with it.
    AccessChanged,
    /// A pause from the phone could not be saved; the worker stopped and
    /// is not restarted automatically.
    PauseUnsaved,
    Failed,
}

impl Health {
    pub fn label(self) -> &'static str {
        match self {
            Health::Stopped => "Stopped",
            Health::ReadingKeychain => "Waiting for Keychain",
            Health::Starting => "Starting...",
            Health::Online => "Online",
            Health::Offline => "Offline (retrying)",
            Health::Revoked => "WeChat binding revoked",
            Health::Keychain => "Keychain unavailable",
            Health::Locked => "Connection locked",
            Health::Folder => "Folder unavailable",
            Health::AccessChanged => "Settings changed elsewhere",
            Health::PauseUnsaved => "Paused from WeChat, not saved",
            Health::Failed => "Stopped after an error",
        }
    }
}

pub fn parse_health(line: &str) -> Option<Health> {
    Some(match line.trim_end().strip_prefix("HEALTH ")? {
        "reading-keychain" => Health::ReadingKeychain,
        "starting" => Health::Starting,
        "online" => Health::Online,
        "offline" => Health::Offline,
        "revoked" => Health::Revoked,
        "stopped" => Health::Stopped,
        "keychain" => Health::Keychain,
        "locked" => Health::Locked,
        "folder" => Health::Folder,
        "access-changed" => Health::AccessChanged,
        "pause-unsaved" => Health::PauseUnsaved,
        "failed" => Health::Failed,
        _ => return None,
    })
}

/// `DOT-ACTIVATE <sha256 hex> <expires unix ms>` from the app.
pub fn parse_activation(line: &str) -> Option<(&str, u64)> {
    let mut parts = line.trim_end().strip_prefix("DOT-ACTIVATE ")?.split(' ');
    let digest = parts.next()?;
    let expires = parts.next()?.parse().ok()?;
    (parts.next().is_none() && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some((digest, expires))
}

/// The app asks the worker for a Dot connection test with this line.
pub const PROBE_LINE: &str = "DOT-PROBE";
const RECONNECT_LINE: &str = "DOT-RECONNECT";

/// What the last Dot connection test showed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Probe {
    #[default]
    None,
    Sent,
    Ok,
    Failed,
}

/// Dot event state reported by the worker as `DOT <label>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DotState {
    #[default]
    Off,
    Waiting,
    Verified,
    Expired,
}

pub fn parse_dot(line: &str) -> Option<&'static str> {
    Some(match line.trim_end().strip_prefix("DOT ")? {
        "waiting" => "waiting",
        "verified" => "verified",
        "expired" => "expired",
        "accepted" => "accepted",
        "cloud-replied" => "cloud-replied",
        "replied" => "replied",
        "probe-sent" => "probe-sent",
        "probe-ok" => "probe-ok",
        "probe-failed" => "probe-failed",
        "reconnect-failed" => "reconnect-failed",
        _ => return None,
    })
}

/// Forwarding paused from the phone (`PHONE paused`) or resumed
/// (`PHONE active`), as reported by the worker.
pub fn parse_phone(line: &str) -> Option<bool> {
    match line.trim_end().strip_prefix("PHONE ")? {
        "paused" => Some(true),
        "active" => Some(false),
        _ => None,
    }
}

/// The app resumes forwarding with this exact line.
pub const RESUME_LINE: &str = "PHONE-RESUME";

/// Only fixed labels cross the process boundary. Never forward paths or credentials.
pub fn failure_label(error: &str) -> &'static str {
    match error {
        "bot token not found in Keychain" | "bot token in Keychain is invalid" => "keychain",
        "another wx2gpt process is already consuming this WeChat binding"
        | "gateway directory locked or unavailable" => "locked",
        e if e.ends_with("cwd must be an existing absolute canonical directory") => "folder",
        _ => "failed",
    }
}

/// Health after the worker's stdout closes: terminal error states stick.
pub fn health_on_exit(last: Health) -> Health {
    match last {
        Health::ReadingKeychain | Health::Starting | Health::Online | Health::Offline => {
            Health::Failed
        }
        _ => last,
    }
}

/// `wx2gpt desktop-worker`: runs the gateway for the paired desktop binding.
pub fn worker_main() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let desktop = crate::desktop::ProfileStore::open().map_err(str::to_owned)?;
        thread::spawn(|| {
            let mut input = BufReader::new(std::io::stdin());
            loop {
                let mut line = String::new();
                match (&mut input).take(MAX_HEALTH_LINE).read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some((digest, expires)) = parse_activation(&line) {
                            crate::dot::events::set_activation(digest, expires);
                        } else if line.trim_end() == RESUME_LINE {
                            gateway::resume_dispatch();
                        } else if line.trim_end() == PROBE_LINE {
                            crate::dot::events::ask_probe();
                        } else if line.trim_end() == RECONNECT_LINE {
                            crate::dot::events::ask_reconnect();
                        } else if let Some(timing) = gateway::Timing::parse_line(&line) {
                            gateway::timing::set_current(timing);
                        }
                    }
                }
            }
            // Parent quit or crashed.
            gateway::request_stop();
            thread::sleep(Duration::from_secs(10));
            std::process::exit(3);
        });
        // A new local signature may prompt for Keychain access. Report this
        // stage separately from the first WeChat long poll.
        println!("HEALTH reading-keychain");
        // Binding, grants and options all come from one snapshot, rechecked
        // after the token was read.
        let (profile, mut setup) = desktop.worker_start(&crate::desktop::Keychain)?;
        match (&profile.binding, profile.dot_events) {
            (Some(b), true) => {
                setup.dot_events = Some(crate::dot::events::EventsSetup {
                    owner_tag: crate::wechat::checkpoint::owner_tag(&b.bot, &b.owner),
                    secrets: Arc::new(crate::desktop::DotKeychain),
                });
            }
            // Off: nothing listens or sends. Also drop any earlier
            // subscription and its secret; a Keychain hiccup must not stop
            // the gateway, the app retries on the next start.
            _ => {
                let _ =
                    crate::dot::events::purge(desktop.dir(), &crate::desktop::DotKeychain, None);
            }
        }
        // Local notifications: the socket follows the worker; each request
        // rechecks the saved opt-in for exactly the binding of this start.
        let binding = profile.binding.clone().ok_or("not paired")?;
        setup.notify = Some(Arc::new(crate::desktop::NotifyGate {
            store: desktop.clone(),
            binding,
        }));
        gateway::run_setup(setup)
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("the desktop worker requires macOS".into())
    }
}

/// A running worker child, optionally paired with `caffeinate -s -w PID`.
pub struct Worker {
    pub(super) started_with: super::Profile,
    child: Child,
    stdin: Option<ChildStdin>,
    health: Arc<Mutex<Health>>,
    dot: Arc<Mutex<DotReport>>,
    /// The latest pause report from the worker, taken once by the app.
    phone: Arc<Mutex<Option<bool>>>,
    awake: Option<Child>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reconnect {
    #[default]
    Idle,
    Pending,
    Failed,
}

/// What the app shows on its Dot page. A reply is only counted once the
/// gateway actually delivered a Dot answer to WeChat in this run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DotReport {
    pub state: DotState,
    /// Dot's endpoint accepted a request (2xx) that has no reply yet.
    pub awaiting: bool,
    /// The agent answered with a correlated reply (a request or the test).
    pub cloud_replied: bool,
    /// WeChat confirmed a Dot reply.
    pub replied: bool,
    pub probe: Probe,
    pub reconnect: Reconnect,
}

impl DotReport {
    /// Applies one `DOT <label>` line. A subscription that is waiting or
    /// expired starts over: an earlier test or reply never counts for the
    /// next one. Refreshing a live subscription keeps them.
    pub fn apply(&mut self, label: &str) {
        match label {
            "waiting" | "expired" => {
                *self = DotReport {
                    state: if label == "waiting" {
                        DotState::Waiting
                    } else {
                        DotState::Expired
                    },
                    ..DotReport::default()
                };
            }
            "verified" => self.state = DotState::Verified,
            _ if self.state != DotState::Verified => {}
            "reconnect-failed" => self.reconnect = Reconnect::Failed,
            "accepted" => self.awaiting = true,
            "cloud-replied" => {
                self.awaiting = false;
                self.cloud_replied = true;
            }
            "probe-sent" => {
                self.probe = Probe::Sent;
                self.reconnect = Reconnect::Idle;
            }
            "probe-ok" => {
                self.probe = Probe::Ok;
                self.cloud_replied = true;
            }
            "probe-failed" => self.probe = Probe::Failed,
            "replied" => {
                self.awaiting = false;
                self.cloud_replied = true;
                self.replied = true;
            }
            _ => {}
        }
    }
}

impl Worker {
    pub fn start(profile: &super::Profile) -> Result<Worker, &'static str> {
        let exe = std::env::current_exe().map_err(|_| "cannot locate the wx2gpt executable")?;
        let mut cmd = Command::new(exe);
        cmd.arg(WORKER_ARG);
        minimal_env(&mut cmd);
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "could not start the worker")?;
        let stdin = child.stdin.take();
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("could not start the worker");
        };
        let health = Arc::new(Mutex::new(Health::Starting));
        let h = health.clone();
        let dot = Arc::new(Mutex::new(DotReport::default()));
        let d = dot.clone();
        let phone = Arc::new(Mutex::new(None));
        let p = phone.clone();
        thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match (&mut reader).take(MAX_HEALTH_LINE).read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        if let Some(state) = parse_health(&line) {
                            let mut last = lock(&h);
                            if *last != Health::Revoked {
                                *last = state;
                            }
                        } else if let Some(paused) = parse_phone(&line) {
                            *lock(&p) = Some(paused);
                        } else if let Some(label) = parse_dot(&line) {
                            lock(&d).apply(label);
                        }
                    }
                }
            }
            let mut last = lock(&h);
            *last = health_on_exit(*last);
            *lock(&d) = DotReport::default();
        });
        let mut worker = Worker {
            started_with: profile.clone(),
            child,
            stdin,
            health,
            dot,
            phone,
            awake: None,
        };
        worker.set_awake(profile.keep_awake);
        Ok(worker)
    }

    /// A signal or a panic is a crash. Configuration, account and storage
    /// errors are ordinary failures and must never trigger another start.
    pub fn crashed(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(Some(status)) if matches!(status.code(), None | Some(101)))
    }

    pub fn awake_active(&mut self) -> bool {
        self.awake
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    pub fn set_awake(&mut self, enabled: bool) -> bool {
        if !enabled || !self.is_running() {
            if let Some(mut helper) = self.awake.take() {
                let _ = helper.kill();
                let _ = helper.wait();
            }
            return !enabled;
        }
        if self
            .awake
            .as_mut()
            .is_some_and(|a| matches!(a.try_wait(), Ok(None)))
        {
            return true;
        }
        let mut cmd = Command::new(CAFFEINATE);
        cmd.args(["-s", "-w", &self.child.id().to_string()]);
        minimal_env(&mut cmd);
        self.awake = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
        self.awake.is_some()
    }

    pub fn health(&self) -> Health {
        *lock(&self.health)
    }

    pub fn dot(&self) -> DotReport {
        *lock(&self.dot)
    }

    /// Applies saved preferences to the running worker without a restart.
    pub fn send_timing(&mut self, timing: &gateway::Timing) -> bool {
        use std::io::Write;
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        timing.valid()
            && stdin.write_all(timing.to_line().as_bytes()).is_ok()
            && stdin.flush().is_ok()
    }

    /// A pause or resume reported since the last call.
    pub fn take_phone_report(&self) -> Option<bool> {
        lock(&self.phone).take()
    }

    fn send_line(&mut self, command: &str) -> bool {
        use std::io::Write;
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        writeln!(stdin, "{command}").is_ok() && stdin.flush().is_ok()
    }

    /// Resumes forwarding after a pause from the phone.
    pub fn send_resume(&mut self) -> bool {
        self.send_line(RESUME_LINE)
    }

    pub fn send_probe(&mut self) -> bool {
        self.send_line(PROBE_LINE)
    }

    /// A confirmed recovery after a failed test, never a successful or
    /// already replaced conversation. The worker acknowledges with waiting.
    pub fn reconnect_dot(&mut self) -> bool {
        {
            let mut report = lock(&self.dot);
            if report.state != DotState::Verified
                || report.probe != Probe::Failed
                || report.cloud_replied
                || report.reconnect == Reconnect::Pending
            {
                return false;
            }
            report.reconnect = Reconnect::Pending;
        }
        if self.send_line(RECONNECT_LINE) {
            return true;
        }
        let mut report = lock(&self.dot);
        if report.reconnect == Reconnect::Pending {
            report.reconnect = Reconnect::Failed;
        }
        false
    }

    /// Hands a one-time activation digest to the worker. Never the code itself.
    pub fn send_activation(&mut self, digest: &str, expires_ms: u64) -> bool {
        use std::io::Write;
        let Some(stdin) = self.stdin.as_mut() else {
            return false;
        };
        let line = format!("DOT-ACTIVATE {digest} {expires_ms}\n");
        parse_activation(&line).is_some()
            && stdin.write_all(line.as_bytes()).is_ok()
            && stdin.flush().is_ok()
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    /// Graceful stop via stdin EOF, then kill after a short grace period.
    pub fn stop(&mut self) {
        drop(self.stdin.take());
        let deadline = Instant::now() + STOP_GRACE;
        while Instant::now() < deadline && self.is_running() {
            thread::sleep(Duration::from_millis(100));
        }
        if self.is_running() {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
        self.set_awake(false);
        let mut h = lock(&self.health);
        if matches!(
            *h,
            Health::ReadingKeychain | Health::Online | Health::Offline | Health::Starting
        ) {
            *h = Health::Stopped;
        }
        *lock(&self.dot) = DotReport::default();
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activation_and_dot_lines() {
        let d = "a".repeat(64);
        assert_eq!(
            parse_activation(&format!("DOT-ACTIVATE {d} 123\n")),
            Some((d.as_str(), 123))
        );
        for bad in [
            "DOT-ACTIVATE abc 1".to_owned(),
            format!("DOT-ACTIVATE {d}"),
            format!("DOT-ACTIVATE {d} 1 2"),
            format!("DOT-ACTIVATE {} 1", "g".repeat(64)),
            format!("HEALTH {d} 1"),
        ] {
            assert_eq!(parse_activation(&bad), None, "{bad}");
        }
        assert_eq!(parse_dot("DOT verified\n"), Some("verified"));
        assert_eq!(parse_phone("PHONE paused\n"), Some(true));
        assert_eq!(parse_phone("PHONE active"), Some(false));
        assert_eq!(parse_phone("PHONE resume"), None);
        assert_eq!(parse_health("PHONE paused"), None);
        assert_eq!(parse_dot("DOT secret"), None);
        for label in ["cloud-replied", "probe-sent", "probe-ok", "probe-failed"] {
            assert_eq!(parse_dot(&format!("DOT {label}\n")), Some(label));
        }
        assert_eq!(parse_health("DOT verified"), None);
    }

    #[test]
    fn reconnect_must_be_acknowledged_by_the_worker() {
        let mut r = DotReport::default();
        r.apply("verified");
        r.apply("probe-failed");
        r.reconnect = Reconnect::Pending;
        r.apply(parse_dot("DOT reconnect-failed\n").unwrap());
        assert_eq!(r.reconnect, Reconnect::Failed);
        assert_eq!(r.state, DotState::Verified);
        r.apply("waiting");
        assert_eq!(r.reconnect, Reconnect::Idle);
        assert_eq!(r.probe, Probe::None);
        r.apply("unknown");
        assert!(!r.replied);
    }

    #[test]
    fn a_new_subscription_never_shows_earlier_success() {
        let mut r = DotReport::default();
        for label in ["verified", "probe-sent", "probe-ok", "replied"] {
            r.apply(label);
        }
        assert!(r.cloud_replied && r.replied && r.probe == Probe::Ok);
        // A refresh of the live subscription keeps what was seen.
        r.apply("verified");
        assert!(r.replied && r.probe == Probe::Ok);
        // Waiting for a new one, or expired: everything starts over.
        for label in ["waiting", "expired"] {
            let mut r = r;
            r.apply(label);
            assert!(!r.cloud_replied && !r.replied && !r.awaiting);
            assert_eq!(r.probe, Probe::None);
            for stale in [
                "probe-ok",
                "cloud-replied",
                "replied",
                "accepted",
                "reconnect-failed",
            ] {
                r.apply(stale);
            }
            assert!(!r.cloud_replied && !r.replied && !r.awaiting);
            assert_eq!(r.reconnect, Reconnect::Idle);
            r.apply("verified");
            assert_eq!(r.state, DotState::Verified);
            assert!(!r.cloud_replied);
        }
    }

    #[test]
    fn health_lines() {
        for (reason, expected) in [
            ("bot token not found in Keychain", Health::Keychain),
            ("gateway directory locked or unavailable", Health::Locked),
            (
                "route x: cwd must be an existing absolute canonical directory",
                Health::Folder,
            ),
            ("other private error", Health::Failed),
        ] {
            let line = format!("HEALTH {}", failure_label(reason));
            assert_eq!(parse_health(&line).map(health_on_exit), Some(expected));
        }
        assert_eq!(
            parse_health("HEALTH reading-keychain"),
            Some(Health::ReadingKeychain)
        );
        assert_eq!(health_on_exit(Health::ReadingKeychain), Health::Failed);
        assert_eq!(parse_health("HEALTH online\n"), Some(Health::Online));
        assert_eq!(parse_health("HEALTH revoked"), Some(Health::Revoked));
        assert_eq!(parse_health("REPLY_CONFIRMED"), None);
        assert_eq!(parse_health("HEALTH online extra"), None);
        assert_eq!(health_on_exit(Health::Online), Health::Failed);
        assert_eq!(health_on_exit(Health::Stopped), Health::Stopped);
        assert_eq!(health_on_exit(Health::Revoked), Health::Revoked);
    }
}
