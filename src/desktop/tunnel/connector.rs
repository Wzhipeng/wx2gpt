//! Keeps at most one helper running, on its own thread, so checking files,
//! starting and watching never block the window. The app only says what it
//! wants (a tunnel and key, or nothing) and reads where things stand.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::health::Cloud;
use super::helper::{self, Helper, HelperError};
use super::input::{RuntimeKey, TunnelId};
use super::process::{Launch, Tunnel};
use super::supervise::{Retry, Verdict, Watch};
use crate::platform::lock;

const STEP: Duration = Duration::from_millis(500);

/// What the app wants running.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub tunnel: TunnelId,
    pub key: RuntimeKey,
}

/// Why the helper is not running and will not start by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Halt {
    /// This build has no bundled helper.
    NoHelper,
    /// The app or its helper was changed after packaging.
    Changed,
    /// The app is in a folder whose path cannot be passed on.
    AppLocation,
    /// The cloud kept refusing: the key, its permission or the tunnel.
    Refused(Cloud),
    /// It kept stopping; automatic restarts are used up.
    KeptStopping,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// Nothing wanted.
    #[default]
    Idle,
    /// Checking the helper and starting it.
    Starting,
    /// Running; what the cloud said last.
    Running(Cloud),
    /// Stopped by itself; it starts again after a short wait.
    Restarting,
    Halted(Halt),
}

enum Msg {
    Want(Option<Wanted>),
    Retry,
}

type Source = fn() -> Result<Helper, HelperError>;

pub struct Connector {
    tx: Option<Sender<Msg>>,
    phase: Arc<Mutex<Phase>>,
    thread: Option<JoinHandle<()>>,
}

impl Connector {
    /// Uses only the helper bundled in this app.
    pub fn new() -> Connector {
        Connector::with_source(helper::bundled)
    }

    fn with_source(source: Source) -> Connector {
        let (tx, rx) = mpsc::channel();
        let phase = Arc::new(Mutex::new(Phase::Idle));
        let shared = phase.clone();
        let thread = thread::spawn(move || run(rx, shared, source));
        Connector {
            tx: Some(tx),
            phase,
            thread: Some(thread),
        }
    }

    /// Starts, replaces or stops the helper. Repeating the same wish is
    /// free.
    pub fn want(&self, wanted: Option<Wanted>) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Want(wanted));
        }
    }

    /// Clears a halt and tries again now.
    pub fn retry(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(Msg::Retry);
        }
    }

    pub fn phase(&self) -> Phase {
        *lock(&self.phase)
    }
}

impl Default for Connector {
    fn default() -> Self {
        Connector::new()
    }
}

impl Connector {
    /// Stops the helper and the thread, and waits for both. For quitting:
    /// the helper ends at once on its stop signal.
    pub fn stop(&mut self) {
        drop(self.tx.take());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        *lock(&self.phase) = Phase::Idle;
    }
}

impl Drop for Connector {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A running helper and the private folder it uses.
struct Running {
    tunnel: Tunnel,
    dir: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.tunnel.stop();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A new private folder with a short path, for the health socket.
fn run_dir() -> Result<PathBuf, &'static str> {
    let mut template = *b"/private/tmp/wx2gpt-XXXXXXXX\0";
    // SAFETY: a writable NUL-terminated template; mkdtemp creates it 0700.
    let made = unsafe { libc::mkdtemp(template.as_mut_ptr().cast()) };
    if made.is_null() {
        return Err("could not prepare the connection folder");
    }
    let path = std::str::from_utf8(&template[..template.len() - 1])
        .map_err(|_| "could not prepare the connection folder")?;
    Ok(PathBuf::from(path))
}

struct State {
    /// Monotonic origin for retry and refusal timing.
    origin: std::time::Instant,
    wanted: Option<Wanted>,
    running: Option<Running>,
    retry: Retry,
    watch: Watch,
    halt: Option<Halt>,
}

impl State {
    fn now(&self) -> u64 {
        u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn reset(&mut self) {
        self.running = None;
        self.retry = Retry::default();
        self.watch = Watch::default();
        self.halt = None;
    }

    fn start(&mut self, wanted: &Wanted, source: Source) -> Phase {
        let helper = match source() {
            Ok(h) => h,
            Err(e) => {
                let halt = match e {
                    HelperError::Missing => Halt::NoHelper,
                    HelperError::Changed => Halt::Changed,
                    HelperError::AppLocation => Halt::AppLocation,
                };
                self.halt = Some(halt);
                return Phase::Halted(halt);
            }
        };
        let started = run_dir().and_then(|dir| {
            let tunnel = Launch::new(&helper, wanted.tunnel.clone(), dir.clone())
                .and_then(|launch| Tunnel::start(&launch, &wanted.key));
            match tunnel {
                Ok(tunnel) => Ok(Running { tunnel, dir }),
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&dir);
                    Err(e)
                }
            }
        });
        match started {
            Ok(running) => {
                self.running = Some(running);
                self.watch = Watch::default();
                Phase::Starting
            }
            Err(_) => self.stopped(),
        }
    }

    /// The helper failed or ended: wait, or give up after the last retry.
    fn stopped(&mut self) -> Phase {
        self.running = None;
        let now = self.now();
        self.retry.failed(now);
        if self.retry.exhausted() {
            self.halt = Some(Halt::KeptStopping);
            Phase::Halted(Halt::KeptStopping)
        } else {
            Phase::Restarting
        }
    }

    fn step(&mut self, source: Source) -> Phase {
        let Some(wanted) = self.wanted.clone() else {
            self.reset();
            return Phase::Idle;
        };
        if let Some(halt) = self.halt {
            return Phase::Halted(halt);
        }
        let Some(running) = &self.running else {
            if self.retry.may_start(self.now()) {
                return self.start(&wanted, source);
            }
            return Phase::Restarting;
        };
        let report = running.tunnel.report();
        if report.exited {
            return self.stopped();
        }
        let now = self.now();
        match self.watch.observe(report.cloud, now) {
            Verdict::GiveUp(cloud) => {
                self.running = None;
                self.halt = Some(Halt::Refused(cloud));
                Phase::Halted(Halt::Refused(cloud))
            }
            Verdict::Settled => {
                self.retry = Retry::default();
                Phase::Running(report.cloud)
            }
            Verdict::Keep => Phase::Running(report.cloud),
        }
    }
}

fn run(rx: Receiver<Msg>, phase: Arc<Mutex<Phase>>, source: Source) {
    let mut state = State {
        origin: std::time::Instant::now(),
        wanted: None,
        running: None,
        retry: Retry::default(),
        watch: Watch::default(),
        halt: None,
    };
    loop {
        match rx.recv_timeout(STEP) {
            Ok(Msg::Want(wanted)) => {
                if wanted != state.wanted {
                    state.reset();
                    state.wanted = wanted;
                }
            }
            Ok(Msg::Retry) => state.reset(),
            Err(RecvTimeoutError::Timeout) => {}
            // The app is quitting: `state` drops and stops the helper.
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let now = state.step(source);
        *lock(&phase) = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn wanted() -> Wanted {
        Wanted {
            tunnel: TunnelId::parse(&format!("tunnel_{}", "0123456789abcdef".repeat(2))).unwrap(),
            key: RuntimeKey::parse(&["sk", "-", "test", "-", &"y".repeat(30)].concat()).unwrap(),
        }
    }

    fn until(c: &Connector, pred: impl Fn(Phase) -> bool) -> Phase {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let p = c.phase();
            if pred(p) || Instant::now() > deadline {
                return p;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// A stand-in helper that waits until it is stopped.
    fn waiting_helper() -> Result<Helper, HelperError> {
        let path = PathBuf::from(format!("/tmp/wx2c-{}", std::process::id()));
        if !path.exists() {
            std::fs::write(&path, "#!/bin/sh\ncat > /dev/null\nsleep 600 & wait\n").unwrap();
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        Ok(Helper {
            path,
            mcp_command: "/bin/cat dot-events".into(),
        })
    }

    #[test]
    fn a_missing_helper_halts_without_retrying_until_asked() {
        let c = Connector::with_source(|| Err(HelperError::Missing));
        c.want(Some(wanted()));
        assert_eq!(
            until(&c, |p| p != Phase::Idle),
            Phase::Halted(Halt::NoHelper)
        );
        c.want(None);
        assert_eq!(until(&c, |p| p == Phase::Idle), Phase::Idle);
        let c = Connector::with_source(|| Err(HelperError::Changed));
        c.want(Some(wanted()));
        assert_eq!(
            until(&c, |p| p != Phase::Idle),
            Phase::Halted(Halt::Changed)
        );
        c.retry();
        assert_eq!(
            until(&c, |p| p != Phase::Idle),
            Phase::Halted(Halt::Changed)
        );
    }

    #[test]
    fn one_helper_runs_while_wanted_and_stops_when_not() {
        let c = Connector::with_source(waiting_helper);
        c.want(Some(wanted()));
        // No health socket from the stand-in: running, cloud not reached.
        assert_eq!(
            until(&c, |p| matches!(p, Phase::Running(_))),
            Phase::Running(Cloud::Starting)
        );
        let count = || {
            let out = std::process::Command::new("/usr/bin/pgrep")
                .args(["-f", &format!("/tmp/wx2c-{}", std::process::id())])
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).lines().count()
        };
        // Asking again does not start a second one.
        c.want(Some(wanted()));
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(count(), 1);
        c.want(None);
        assert_eq!(until(&c, |p| p == Phase::Idle), Phase::Idle);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(count(), 0);
        // Quitting stops a running helper too.
        c.want(Some(wanted()));
        until(&c, |p| matches!(p, Phase::Running(_)));
        drop(c);
        assert_eq!(count(), 0);
        let _ = std::fs::remove_file(format!("/tmp/wx2c-{}", std::process::id()));
    }
}
