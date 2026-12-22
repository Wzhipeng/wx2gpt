//! Private temporary files for confirmed WeChat requests. A running task
//! keeps its file. If Codex lost contact, the file can serve its queued
//! turn until it expires. The directory stays outside the project.
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::platform::{self, lock, private_fs};

const LIMIT: usize = 8;
const RETAIN: Duration = Duration::from_secs(24 * 60 * 60);
const PREFIX: &str = "file-";

pub(in crate::gateway) struct Inbox {
    root: PathBuf,
    last_sweep: Mutex<Option<std::time::Instant>>,
    active: Mutex<HashSet<PathBuf>>,
}

impl Inbox {
    pub(in crate::gateway) fn new(state_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            root: state_dir.join("incoming"),
            last_sweep: Mutex::new(None),
            active: Mutex::new(HashSet::new()),
        })
    }

    pub(in crate::gateway) fn stage(
        self: &Arc<Self>,
        bytes: &[u8],
        extension: Option<&str>,
        allowed: &dyn Fn() -> bool,
    ) -> Result<StagedFile, &'static str> {
        let parent = self.root.parent().ok_or("state directory unavailable")?;
        private_fs::check_private_dir(parent)?;
        let _settings =
            private_fs::lock_file_wait(&parent.join("desktop.lock"), Duration::from_millis(500))?;
        if !allowed() {
            return Err("saved access changed");
        }
        private_fs::ensure_private_dir(&self.root)?;
        let root = fs::canonicalize(&self.root).map_err(|_| "incoming folder unavailable")?;
        let mut active = lock(&self.active);
        let count =
            prune(&root, &active, SystemTime::now()).map_err(|_| "incoming folder unavailable")?;
        if count >= LIMIT {
            return Err("too many temporary files");
        }
        let id = platform::hex(&platform::random::<16>()?);
        let ext = extension.filter(|s| extension_ok(s)).unwrap_or("bin");
        let name = format!("{PREFIX}{id}.{ext}");
        let path = root.join(&name);
        private_fs::write_private_atomic(&root, &name, bytes)?;
        let meta = fs::symlink_metadata(&path).map_err(|_| "incoming file unavailable")?;
        if !private_fs::private_file_ok(&meta, private_fs::uid()) {
            return Err("incoming file is not private");
        }
        active.insert(path.clone());
        Ok(StagedFile {
            inbox: Arc::clone(self),
            path,
            identity: (meta.dev(), meta.ino()),
            keep: false,
        })
    }

    pub(in crate::gateway) fn expire(&self) {
        let now = std::time::Instant::now();
        let mut last = lock(&self.last_sweep);
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_secs(60)) {
            return;
        }
        *last = Some(now);
        drop(last);
        if private_fs::check_private_dir(&self.root).is_ok() {
            if let Ok(path) = fs::canonicalize(&self.root) {
                let _ = prune(&path, &lock(&self.active), SystemTime::now());
            }
        }
    }
}

pub(in crate::gateway) struct StagedFile {
    inbox: Arc<Inbox>,
    path: PathBuf,
    identity: (u64, u64),
    keep: bool,
}

impl StagedFile {
    pub(in crate::gateway) fn path(&self) -> &Path {
        &self.path
    }

    pub(in crate::gateway) fn preserve(mut self) {
        self.keep = true;
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        let mut active = lock(&self.inbox.active);
        if !self.keep
            && fs::symlink_metadata(&self.path).ok().is_some_and(|m| {
                private_fs::private_file_ok(&m, private_fs::uid())
                    && (m.dev(), m.ino()) == self.identity
            })
        {
            let _ = fs::remove_file(&self.path);
        }
        active.remove(&self.path);
    }
}

/// On a new pairing, clear only files created by this app.
pub(in crate::gateway) fn discard(state_dir: &Path) -> Result<(), &'static str> {
    let root = state_dir.join("incoming");
    let meta = match fs::symlink_metadata(&root) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other.map_err(|_| "incoming folder unavailable")?,
    };
    if !private_fs::private_dir_ok(&meta, private_fs::uid()) {
        return Ok(());
    }
    let entries = fs::read_dir(root).map_err(|_| "incoming folder unavailable")?;
    for entry in entries {
        let entry = entry.map_err(|_| "incoming file unavailable")?;
        if entry.file_name().to_str().is_some_and(staged_name)
            && fs::symlink_metadata(entry.path())
                .ok()
                .is_some_and(|m| private_fs::private_file_ok(&m, private_fs::uid()))
        {
            match fs::remove_file(entry.path()) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err("could not clear a staged file"),
            }
        }
    }
    Ok(())
}

fn extension_ok(ext: &str) -> bool {
    !ext.is_empty() && ext.len() <= 12 && ext.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn staged_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .and_then(|rest| rest.split_once('.'))
        .is_some_and(|(id, ext)| {
            id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) && extension_ok(ext)
        })
}

fn prune(root: &Path, active: &HashSet<PathBuf>, now: SystemTime) -> std::io::Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.to_str().is_some_and(staged_name) {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if !active.contains(&path)
            && private_fs::private_file_ok(&meta, private_fs::uid())
            && meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age >= RETAIN)
            && fs::remove_file(&path).is_ok()
        {
            continue;
        }
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::private_fs::testdir::TempDir;

    #[test]
    fn keeps_original_bytes_and_expires_only_its_inactive_files() {
        let temp = TempDir::new();
        let inbox = Inbox::new(&temp.0);
        let bytes = b"\x00A\xff\x80";
        let file = inbox.stage(bytes, Some("unknown"), &|| true).unwrap();
        let path = file.path().to_owned();
        assert_eq!(path.extension().unwrap(), "unknown");
        assert_eq!(private_fs::read_private(&path, 100).unwrap(), bytes);
        let extra = path.with_file_name("my-own-note.txt");
        fs::write(&extra, "untouched").unwrap();

        let future = SystemTime::now() + RETAIN + Duration::from_secs(5);
        let root = path.parent().unwrap();
        assert_eq!(prune(root, &lock(&inbox.active), future).unwrap(), 1);
        file.preserve();
        assert_eq!(prune(root, &lock(&inbox.active), future).unwrap(), 0);
        assert!(!path.exists());
        assert!(extra.exists());

        let fresh = inbox.stage(bytes, Some("../../private"), &|| true).unwrap();
        assert_eq!(fresh.path().extension().unwrap(), "bin");
        let path = fresh.path().to_owned();
        drop(fresh);
        assert!(!path.exists());

        let other_pairing = inbox.stage(bytes, Some("pdf"), &|| true).unwrap();
        let path = other_pairing.path().to_owned();
        other_pairing.preserve();
        discard(&temp.0).unwrap();
        assert!(!path.exists());
        assert!(extra.exists());
    }
}
