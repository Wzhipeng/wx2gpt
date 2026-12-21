//! Private file storage: owner-only directories and files, no symlinks,
//! no hard links, atomic fsynced writes and the per-binding consumer lock.

use std::fs::{self, DirBuilder, File, Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use crate::platform;

pub fn uid() -> u32 {
    // SAFETY: getuid has no preconditions and cannot fail.
    unsafe { libc::getuid() }
}

pub fn private_dir_ok(meta: &Metadata, uid: u32) -> bool {
    meta.file_type().is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o077 == 0
}

pub fn private_file_ok(meta: &Metadata, uid: u32) -> bool {
    meta.file_type().is_file()
        && meta.uid() == uid
        && meta.nlink() == 1
        && meta.permissions().mode() & 0o077 == 0
}

pub fn check_private_dir(path: &Path) -> Result<(), &'static str> {
    let meta = fs::symlink_metadata(path).map_err(|_| "directory unavailable")?;
    if private_dir_ok(&meta, uid()) {
        Ok(())
    } else {
        Err("directory must be owned by you, mode 0700, and not a symlink")
    }
}

/// Creates a new 0700 directory; fails if anything already exists there.
pub fn create_private_dir_new(path: &Path) -> Result<(), &'static str> {
    DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => "target already exists; init only creates a new directory",
            _ => "could not create directory",
        })?;
    check_private_dir(path)
}

/// Uses an existing private directory or creates it (parent must exist).
pub fn ensure_private_dir(path: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(path) {
        Ok(_) => check_private_dir(path),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            DirBuilder::new()
                .mode(0o700)
                .create(path)
                .map_err(|_| "could not create private directory")?;
            check_private_dir(path)
        }
        Err(_) => Err("directory unavailable"),
    }
}

/// Reads a private regular file without following symlinks.
pub fn read_private(path: &Path, max: u64) -> Result<Vec<u8>, &'static str> {
    read_private_opt(path, max)?.ok_or("file unavailable")
}

pub fn read_private_opt(path: &Path, max: u64) -> Result<Option<Vec<u8>>, &'static str> {
    let before = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err("file unavailable"),
    };
    let uid = uid();
    if !private_file_ok(&before, uid) {
        return Err("file must be a private (0600) regular file with one link");
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| "file unavailable")?;
    let after = file.metadata().map_err(|_| "file unavailable")?;
    if !private_file_ok(&after, uid) || after.dev() != before.dev() || after.ino() != before.ino() {
        return Err("file changed while opening");
    }
    let mut buf = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "file unreadable")?;
    if buf.len() as u64 > max {
        return Err("file too large");
    }
    Ok(Some(buf))
}

/// Writes `name` inside private `dir` atomically: temp file (0600), fsync,
/// rename, then fsync the directory.
pub fn write_private_atomic(dir: &Path, name: &str, data: &[u8]) -> Result<(), &'static str> {
    check_private_dir(dir)?;
    let target = dir.join(name);
    if let Ok(meta) = fs::symlink_metadata(&target) {
        if !private_file_ok(&meta, uid()) {
            return Err("existing file is not a private regular file");
        }
    }
    let tmp = dir.join(format!(
        ".{name}.{}.tmp",
        platform::hex(&platform::random::<8>()?)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)
            .map_err(|_| "could not create temporary file")?;
        file.write_all(data).map_err(|_| "write failed")?;
        file.sync_all().map_err(|_| "fsync failed")?;
        drop(file);
        fs::rename(&tmp, &target).map_err(|_| "rename failed")?;
        File::open(dir)
            .and_then(|d| d.sync_all())
            .map_err(|_| "directory fsync failed")
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Home directory of the current user, which must be a directory they own.
pub fn home_dir() -> Result<PathBuf, &'static str> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("home directory unavailable")?);
    if !home.is_absolute() {
        return Err("home directory unavailable");
    }
    let meta = fs::metadata(&home).map_err(|_| "home directory unavailable")?;
    if !meta.is_dir() || meta.uid() != uid() {
        return Err("home directory is not owned by the current user");
    }
    Ok(home)
}

/// Exclusive, process-lifetime lock for one consumer per WeChat binding,
/// shared by every config directory: `~/.wx2gpt/locks/<binding-tag>.lock`.
pub struct BindingLock {
    _file: File,
}

impl BindingLock {
    pub fn acquire(tag: &str) -> Result<BindingLock, &'static str> {
        let base = home_dir()?.join(".wx2gpt");
        ensure_private_dir(&base)?;
        let locks = base.join("locks");
        ensure_private_dir(&locks)?;
        let file = lock_file(&locks.join(format!("{tag}.lock")))
            .map_err(|_| "another wx2gpt process is already consuming this WeChat binding")?;
        Ok(BindingLock { _file: file })
    }
}

/// Like `lock_file`, but waits up to `wait` for another holder to finish.
/// For short critical sections such as a settings read-modify-write.
pub fn lock_file_wait(path: &Path, wait: std::time::Duration) -> Result<File, &'static str> {
    let deadline = std::time::Instant::now() + wait;
    loop {
        match lock_file(path) {
            Err("already locked") if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            other => return other,
        }
    }
}

/// Opens (creating 0600) a private lock file and takes a non-blocking
/// exclusive flock held for the life of the returned file.
pub fn lock_file(path: &Path) -> Result<File, &'static str> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|_| "could not open lock file")?;
    let meta = file.metadata().map_err(|_| "could not open lock file")?;
    if !private_file_ok(&meta, uid()) {
        return Err("lock file is not private");
    }
    // SAFETY: valid open descriptor owned by `file`.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err("already locked");
    }
    Ok(file)
}

/// Effective uid of the process on the other end of a Unix socket.
pub fn peer_uid(stream: &UnixStream) -> Option<u32> {
    let fd = stream.as_raw_fd();
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        // SAFETY: fd is a valid socket; out-pointers are valid.
        let rc = unsafe { libc::getpeereid(fd, &mut uid, &mut gid) };
        (rc == 0).then_some(uid)
    }
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: fd is a valid socket; buffer and length match ucred.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                &mut cred as *mut libc::ucred as *mut libc::c_void,
                &mut len,
            )
        };
        (rc == 0).then_some(cred.uid)
    }
    #[cfg(not(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "linux"
    )))]
    {
        let _ = fd;
        None
    }
}

#[cfg(test)]
pub(crate) mod testdir {
    use super::*;

    /// Fresh private temp directory removed on drop.
    pub struct TempDir(pub PathBuf);

    impl TempDir {
        pub fn new() -> TempDir {
            let path = std::env::temp_dir().join(format!(
                "wx2gpt-test-{}",
                platform::hex(&platform::random::<8>().unwrap())
            ));
            create_private_dir_new(&path).unwrap();
            TempDir(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testdir::TempDir;
    use super::*;
    use std::fs::Permissions;

    #[test]
    fn private_storage_rules() {
        let t = TempDir::new();
        assert!(check_private_dir(&t.0).is_ok());
        write_private_atomic(&t.0, "a.json", b"{}").unwrap();
        assert_eq!(read_private(&t.0.join("a.json"), 16).unwrap(), b"{}");
        assert!(read_private(&t.0.join("a.json"), 1).is_err());
        assert_eq!(read_private_opt(&t.0.join("missing"), 16).unwrap(), None);

        // World-readable file.
        fs::set_permissions(t.0.join("a.json"), Permissions::from_mode(0o644)).unwrap();
        assert!(read_private(&t.0.join("a.json"), 16).is_err());
        fs::set_permissions(t.0.join("a.json"), Permissions::from_mode(0o600)).unwrap();

        // Hard link.
        fs::hard_link(t.0.join("a.json"), t.0.join("b.json")).unwrap();
        assert!(read_private(&t.0.join("a.json"), 16).is_err());
        fs::remove_file(t.0.join("b.json")).unwrap();
        assert!(read_private(&t.0.join("a.json"), 16).is_ok());

        // Symlink.
        std::os::unix::fs::symlink(t.0.join("a.json"), t.0.join("c.json")).unwrap();
        assert!(read_private(&t.0.join("c.json"), 16).is_err());

        // Group-readable directory.
        let sub = t.0.join("sub");
        create_private_dir_new(&sub).unwrap();
        assert!(create_private_dir_new(&sub).is_err());
        fs::set_permissions(&sub, Permissions::from_mode(0o750)).unwrap();
        assert!(check_private_dir(&sub).is_err());
        assert!(write_private_atomic(&sub, "x", b"1").is_err());

        // Symlinked directory.
        std::os::unix::fs::symlink(&t.0, t.0.join("link")).unwrap();
        assert!(check_private_dir(&t.0.join("link")).is_err());
    }
}
