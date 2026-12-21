//! One running helper: fixed arguments, a cleared environment, the key on a
//! private pipe, its own process group, and a monitor thread that reads its
//! health report. Stopping it ends the helper and anything it started.

use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::health::{self, Cloud};
use super::helper::Helper;
use super::input::{RuntimeKey, TunnelId};
use crate::platform::private_fs;

const SOCKET: &str = "health.sock";
/// A Unix socket path must fit in `sockaddr_un` (104 bytes on macOS).
const MAX_SOCKET_PATH: usize = 100;
const POLL: Duration = Duration::from_secs(2);
const STOP_GRACE: Duration = Duration::from_secs(3);

/// How a helper is started. Built only from a verified [`Helper`].
#[derive(Debug, Clone)]
pub struct Launch {
    program: PathBuf,
    mcp_command: String,
    tunnel: TunnelId,
    /// Private run folder: the health socket and an empty config folder,
    /// so no tunnel-client profile of the user's is ever read.
    dir: PathBuf,
    home: PathBuf,
}

impl Launch {
    pub fn new(helper: &Helper, tunnel: TunnelId, dir: PathBuf) -> Result<Launch, &'static str> {
        Launch::with_program(helper.path.clone(), helper.mcp_command.clone(), tunnel, dir)
    }

    fn with_program(
        program: PathBuf,
        mcp_command: String,
        tunnel: TunnelId,
        dir: PathBuf,
    ) -> Result<Launch, &'static str> {
        let home = private_fs::home_dir()?;
        let launch = Launch {
            program,
            mcp_command,
            tunnel,
            dir,
            home,
        };
        let socket = launch.socket();
        if socket.as_os_str().len() > MAX_SOCKET_PATH {
            return Err("the wx2gpt settings folder path is too long");
        }
        Ok(launch)
    }

    pub fn socket(&self) -> PathBuf {
        self.dir.join(SOCKET)
    }

    fn config_dir(&self) -> PathBuf {
        self.dir.join("config")
    }

    /// Never the key: it is read from the helper's standard input.
    fn args(&self) -> Vec<String> {
        [
            "run",
            "--control-plane.tunnel-id",
            self.tunnel.as_str(),
            "--control-plane.api-key",
            "file:/dev/fd/0",
            "--health.unix-socket",
            &self.socket().to_string_lossy(),
            "--admin-ui.enabled=false",
            "--mcp.command",
            &self.mcp_command,
            // When the events server ends (the app is gone), so does the helper.
            "--mcp.stdio-failure-policy",
            "exit",
            // The first answer comes quickly, so the page shows the result soon.
            "--control-plane.initial-poll-timeout",
            "2s",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// The whole environment: nothing inherited, so no proxy, endpoint,
    /// profile or key variable reaches the helper or `dot-events`.
    fn env(&self) -> Vec<(&'static str, String)> {
        vec![
            ("HOME", self.home.to_string_lossy().into_owned()),
            ("PATH", "/usr/bin:/bin".to_owned()),
            (
                "XDG_CONFIG_HOME",
                self.config_dir().to_string_lossy().into_owned(),
            ),
            ("TMPDIR", self.config_dir().to_string_lossy().into_owned()),
        ]
    }
}

/// What the monitor saw last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Report {
    pub cloud: Cloud,
    /// The helper ended on its own.
    pub exited: bool,
}

pub struct Tunnel {
    child: Arc<Mutex<Child>>,
    report: Arc<Mutex<Report>>,
    done: Arc<AtomicBool>,
    monitor: Option<JoinHandle<()>>,
    stopped: bool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// True once `pid` has exited, without reaping it: while it is a zombie its
/// process group id cannot be reused, so the group can still be signalled.
fn ended(pid: i32) -> bool {
    // SAFETY: a zeroed siginfo_t is a valid out parameter for waitid.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let r = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    r == 0 && info.si_pid == pid
}

fn signal_group(pid: i32, signal: libc::c_int) {
    // SAFETY: the group is this helper's own (process_group(0)) and its
    // leader is not reaped yet.
    unsafe { libc::killpg(pid, signal) };
}

/// Removes a stale socket of ours; anything else there is an error.
fn clear_socket(path: &Path) -> Result<(), &'static str> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    match std::fs::symlink_metadata(path) {
        Err(_) => Ok(()),
        Ok(m) if m.file_type().is_socket() && m.uid() == private_fs::uid() => {
            std::fs::remove_file(path).map_err(|_| "could not prepare the connection folder")
        }
        Ok(_) => Err("could not prepare the connection folder"),
    }
}

impl Tunnel {
    /// Starts the helper and hands it `key` on its standard input.
    pub fn start(launch: &Launch, key: &RuntimeKey) -> Result<Tunnel, &'static str> {
        private_fs::ensure_private_dir(&launch.dir)?;
        private_fs::ensure_private_dir(&launch.config_dir())?;
        clear_socket(&launch.socket())?;
        let mut child = Command::new(&launch.program)
            .args(launch.args())
            .env_clear()
            .envs(launch.env())
            .current_dir(&launch.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .map_err(|_| "the connection helper could not start")?;
        let handed = child
            .stdin
            .take()
            .is_some_and(|mut pipe| pipe.write_all(key.expose().as_bytes()).is_ok());
        let pid = child.id() as i32;
        let mut tunnel = Tunnel {
            child: Arc::new(Mutex::new(child)),
            report: Arc::new(Mutex::new(Report::default())),
            done: Arc::new(AtomicBool::new(false)),
            monitor: None,
            stopped: false,
        };
        if !handed {
            tunnel.stop();
            return Err("the connection helper could not start");
        }
        let (report, done, socket) = (tunnel.report.clone(), tunnel.done.clone(), launch.socket());
        tunnel.monitor = Some(thread::spawn(move || {
            while !done.load(Ordering::SeqCst) {
                if ended(pid) {
                    // Whatever it started goes too.
                    signal_group(pid, libc::SIGKILL);
                    lock(&report).exited = true;
                    return;
                }
                let seen = health::fetch(&socket).map(|answer| health::classify(&answer));
                let mut r = lock(&report);
                r.cloud = health::after(r.cloud, seen);
                drop(r);
                let until = Instant::now() + POLL;
                while Instant::now() < until && !done.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }));
        Ok(tunnel)
    }

    pub fn report(&self) -> Report {
        *lock(&self.report)
    }

    /// Ends the helper and its process group, then reaps it. Safe to call
    /// more than once; also runs on drop.
    pub fn stop(&mut self) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        self.done.store(true, Ordering::SeqCst);
        if let Some(m) = self.monitor.take() {
            let _ = m.join();
        }
        let mut child = lock(&self.child);
        let pid = child.id() as i32;
        signal_group(pid, libc::SIGTERM);
        let deadline = Instant::now() + STOP_GRACE;
        while !ended(pid) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        signal_group(pid, libc::SIGKILL);
        let _ = child.wait();
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        // Short: the socket path must stay under the sockaddr limit.
        let dir = PathBuf::from(format!("/tmp/wx2t-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    /// A stand-in helper: records its arguments, environment names and the
    /// key it read, starts a child of its own, then waits.
    fn fake_helper(dir: &Path, script: &str) -> PathBuf {
        let path = dir.join("fake-helper");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn launch(dir: &Path, program: PathBuf) -> Launch {
        let id = TunnelId::parse(&format!("tunnel_{}", "0123456789abcdef".repeat(2))).unwrap();
        Launch::with_program(program, "/bin/cat dot-events".into(), id, dir.join("run")).unwrap()
    }

    fn key() -> RuntimeKey {
        RuntimeKey::parse(&["sk", "-", "test", "-", &"x".repeat(30)].concat()).unwrap()
    }

    fn alive(pid: i32) -> bool {
        unsafe { libc::kill(pid, 0) == 0 }
    }

    fn wait_for(path: &Path) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(s) = std::fs::read_to_string(path) {
                if s.ends_with('\n') {
                    return s;
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        panic!("{} never appeared", path.display());
    }

    #[test]
    fn the_key_goes_only_through_the_pipe_and_stop_ends_the_group() {
        let dir = scratch("pipe");
        let out = dir.join("out");
        std::fs::create_dir(&out).unwrap();
        let o = out.display();
        let program = fake_helper(
            &dir,
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > {o}/args\nenv | cut -d= -f1 | sort > {o}/env.tmp; mv {o}/env.tmp {o}/env\n\
                 cat > {o}/key.tmp; echo >> {o}/key.tmp; mv {o}/key.tmp {o}/key\n\
                 sleep 600 & echo $! > {o}/kid.tmp; mv {o}/kid.tmp {o}/kid\nwait\n"
            ),
        );
        let l = launch(&dir, program);
        let mut tunnel = Tunnel::start(&l, &key()).unwrap();
        let k = wait_for(&out.join("key"));
        assert_eq!(k.trim_end(), key().expose());
        let args = std::fs::read_to_string(out.join("args")).unwrap();
        assert!(!args.contains(key().expose()));
        assert!(args.contains("file:/dev/fd/0"));
        assert!(args.contains("--admin-ui.enabled=false"));
        let env = std::fs::read_to_string(out.join("env")).unwrap();
        let names: Vec<&str> = env
            .lines()
            .filter(|n| !["PWD", "SHLVL", "_"].contains(n))
            .collect();
        assert_eq!(names, ["HOME", "PATH", "TMPDIR", "XDG_CONFIG_HOME"]);
        let kid: i32 = wait_for(&out.join("kid")).trim().parse().unwrap();
        assert!(alive(kid));
        assert_eq!(tunnel.report(), Report::default());
        tunnel.stop();
        let deadline = Instant::now() + Duration::from_secs(3);
        while alive(kid) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!alive(kid), "the helper's own child outlived stop");
        tunnel.stop();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_helper_that_ends_by_itself_is_reported_and_cleaned_up() {
        let dir = scratch("exit");
        let o = dir.display();
        let program = fake_helper(
            &dir,
            &format!("#!/bin/sh\ncat > /dev/null\nsleep 600 & echo $! > {o}/kid.tmp; mv {o}/kid.tmp {o}/kid\nexit 3\n"),
        );
        let tunnel = Tunnel::start(&launch(&dir, program), &key()).unwrap();
        let kid: i32 = wait_for(&dir.join("kid")).trim().parse().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !tunnel.report().exited && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(tunnel.report().exited);
        thread::sleep(Duration::from_millis(200));
        assert!(!alive(kid));
        drop(tunnel);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_arguments_are_fixed() {
        let dir = scratch("args");
        let l = launch(&dir, dir.join("x"));
        let args = l.args();
        assert_eq!(args[0], "run");
        assert!(args
            .windows(2)
            .any(|w| w[0] == "--mcp.command" && w[1] == "/bin/cat dot-events"));
        assert!(args
            .windows(2)
            .any(|w| w[0] == "--health.unix-socket" && w[1].ends_with("/run/health.sock")));
        for flag in [
            "--http-proxy",
            "--control-plane.base-url",
            "--profile",
            "--config",
            "--allow-remote-ui",
        ] {
            assert!(!args.iter().any(|a| a.starts_with(flag)), "{flag}");
        }
        let long = PathBuf::from(format!("/tmp/{}", "d".repeat(120)));
        assert!(
            Launch::with_program(dir.join("x"), String::new(), l.tunnel.clone(), long).is_err()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }
}
