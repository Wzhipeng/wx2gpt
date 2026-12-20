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
        "failed" => Health::Failed,
        _ => return None,
    })
}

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
            let mut buf = [0u8; 64];
            let mut stdin = std::io::stdin();
            while matches!(stdin.read(&mut buf), Ok(n) if n > 0) {}
            // Parent quit or crashed.
            gateway::request_stop();
            thread::sleep(Duration::from_secs(10));
            std::process::exit(3);
        });
        // A new local signature may prompt for Keychain access. Report this
        // stage separately from the first WeChat long poll.
        println!("HEALTH reading-keychain");
        let setup = desktop.worker_setup(&crate::desktop::Keychain)?;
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
    awake: Option<Child>,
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
                        }
                    }
                }
            }
            let mut last = lock(&h);
            *last = health_on_exit(*last);
        });
        let mut worker = Worker {
            started_with: profile.clone(),
            child,
            stdin,
            health,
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
