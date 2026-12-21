//! Ends a helper process when the app that started it is gone, even after a
//! crash or a forced quit, so nothing keeps running with its credentials.

/// Blocks until process `pid` exits. Returns at once if it is already gone
/// or cannot be watched. Uses a kqueue exit event: no polling, and the
/// watch is tied to that process, not to a reusable number.
#[cfg(target_os = "macos")]
pub fn wait_for_exit(pid: u32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    // SAFETY: plain kqueue calls on a descriptor this function owns.
    unsafe {
        let kq = libc::kqueue();
        if kq < 0 {
            return;
        }
        let mut change: libc::kevent = std::mem::zeroed();
        change.ident = pid as libc::uintptr_t;
        change.filter = libc::EVFILT_PROC;
        change.flags = libc::EV_ADD | libc::EV_ONESHOT;
        change.fflags = libc::NOTE_EXIT;
        let mut event: libc::kevent = std::mem::zeroed();
        loop {
            let n = libc::kevent(kq, &change, 1, &mut event, 1, std::ptr::null());
            let interrupted =
                n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
            if !interrupted {
                break;
            }
        }
        libc::close(kq);
    }
}

/// Exits this process once `pid` has exited.
#[cfg(target_os = "macos")]
pub fn exit_with(pid: u32) {
    std::thread::spawn(move || {
        wait_for_exit(pid);
        std::process::exit(0);
    });
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::time::{Duration, Instant};

    #[test]
    fn the_watch_ends_when_the_process_does() {
        let mut child = std::process::Command::new("/bin/sleep")
            .arg("0.3")
            .spawn()
            .unwrap();
        let pid = child.id();
        let started = Instant::now();
        let watcher = std::thread::spawn(move || super::wait_for_exit(pid));
        let _ = child.wait();
        watcher.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(5));
        // Already gone: returns at once.
        let quick = Instant::now();
        super::wait_for_exit(pid);
        assert!(quick.elapsed() < Duration::from_secs(1));
    }
}
