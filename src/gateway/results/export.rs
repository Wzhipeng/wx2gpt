//! The folder a `验收` / `deliver` task saves its files into, and what may
//! come back out of it.
//!
//! Each task gets a fresh folder with a random name under
//! `<project>/.wx2gpt-deliver/`, created 0700 and held open by descriptor
//! from the start. Files are read only through that descriptor, one name
//! at a time with `O_NOFOLLOW`, so a symlink, a swapped parent folder or a
//! path named in a message or in Codex's answer is never followed. Only
//! plain files that this user owns, with one link, written after the
//! folder was made, with a fixed set of extensions and matching content,
//! within the size and count limits, are returned; the rest are only
//! counted. Text must be UTF-8 and pass the credential and personal-path
//! checks; a PDF cannot be checked and is flagged.
//!
//! The project folder is opened one component at a time from `/`, so a
//! link anywhere on the way fails closed. At most 64 entries are looked
//! at. Cleanup removes only plain files created in that folder after it
//! was made and still the same file (never recursively, never through a
//! link), then the task folder if it is still the one made here and
//! empty, and the shared parent only if this task made it.

use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform::{hex, private_fs, random};
use crate::redaction;
use crate::wechat::MAX_MEDIA_BYTES;

/// The shared parent inside the project folder.
pub(in crate::gateway) const ROOT_NAME: &str = ".wx2gpt-deliver";
/// At most this many files come back from one task.
pub(in crate::gateway) const MAX_FILES: usize = 5;
/// All files of one task together.
pub(in crate::gateway) const MAX_TOTAL_BYTES: u64 = 24 * 1024 * 1024;
const MAX_NAME: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Format {
    Png,
    Jpeg,
    Text,
    Markdown,
    Pdf,
}

impl Format {
    fn from_name(name: &str) -> Option<Self> {
        let (_, ext) = name.rsplit_once('.')?;
        Some(match ext.to_ascii_lowercase().as_str() {
            "png" => Self::Png,
            "jpg" | "jpeg" => Self::Jpeg,
            "txt" => Self::Text,
            "md" => Self::Markdown,
            "pdf" => Self::Pdf,
            _ => return None,
        })
    }

    /// The extension the file is sent under.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Text => "txt",
            Self::Markdown => "md",
            Self::Pdf => "pdf",
        }
    }

    pub fn is_image(self) -> bool {
        matches!(self, Self::Png | Self::Jpeg)
    }

    fn content_ok(self, bytes: &[u8]) -> Result<(), Skipped> {
        let matches = match self {
            Self::Png => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
            Self::Jpeg => bytes.starts_with(&[0xff, 0xd8, 0xff]),
            Self::Pdf => bytes.starts_with(b"%PDF-"),
            Self::Text | Self::Markdown => {
                let Ok(text) = std::str::from_utf8(bytes) else {
                    return Err(Skipped::Content);
                };
                if text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
                {
                    return Err(Skipped::Content);
                }
                if redaction::secret_in_code(text) || redaction::personal_path(text) {
                    return Err(Skipped::Sensitive);
                }
                true
            }
        };
        if matches {
            Ok(())
        } else {
            Err(Skipped::Content)
        }
    }
}

/// One file that may be sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) struct Artifact {
    pub format: Format,
    pub bytes: Vec<u8>,
}

/// Why a file in the folder was not returned. Names are never echoed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::gateway) enum Skipped {
    /// Not letters, digits, `.`, `_` or `-`, too long, hidden, or an
    /// extension that is not PNG, JPEG, TXT, MD or PDF.
    Name,
    /// A symlink or a file with more than one link.
    Link,
    /// A folder, device, pipe, another user's file, or one that changed
    /// while it was read.
    NotPlain,
    /// Older than the folder: not written by this task.
    Stale,
    Empty,
    /// Over 16 MiB, or over the 24 MiB total.
    TooLarge,
    /// The content does not match the extension, or text is not UTF-8.
    Content,
    /// Text that may hold a credential or a personal path.
    Sensitive,
    /// More than [`MAX_FILES`].
    TooMany,
}

#[derive(Debug, Default)]
pub(in crate::gateway) struct Collected {
    /// In name order.
    pub files: Vec<Artifact>,
    pub skipped: Vec<Skipped>,
}

/// A file or folder as first seen: device and inode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Identity {
    dev: u64,
    ino: u64,
}

impl Identity {
    fn of(meta: &Metadata) -> Self {
        Identity {
            dev: meta.dev(),
            ino: meta.ino(),
        }
    }
}

/// A plain file this folder may remove: its name and identity when read.
struct Owned {
    name: CString,
    id: Identity,
}

pub(in crate::gateway) struct ExportDir {
    project: OwnedFd,
    root: OwnedFd,
    root_id: Identity,
    /// The shared parent was made for this task, so it may go when empty.
    made_root: bool,
    dir: OwnedFd,
    dir_id: Identity,
    name: CString,
    path: PathBuf,
    created: i64,
    owned: Vec<Owned>,
}

/// At most this many entries of the folder are looked at.
pub(in crate::gateway) const MAX_ENTRIES: usize = 64;

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn open_dir_at(at: libc::c_int, name: &CStr) -> Option<OwnedFd> {
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `name` is NUL-terminated and `at` is a valid descriptor or
    // AT_FDCWD.
    let fd = unsafe { libc::openat(at, name.as_ptr(), flags) };
    // SAFETY: a non-negative result is a descriptor we now own.
    (fd >= 0).then(|| unsafe { OwnedFd::from_raw_fd(fd) })
}

/// Opens an absolute folder one component at a time from `/`, never
/// through a link anywhere along the way.
fn open_dir_path(path: &Path) -> Option<OwnedFd> {
    let mut fd = open_dir_at(libc::AT_FDCWD, c"/")?;
    for part in path.components() {
        match part {
            Component::RootDir => {}
            Component::Normal(name) => {
                let name = CString::new(name.as_bytes()).ok()?;
                fd = open_dir_at(fd.as_raw_fd(), &name)?;
            }
            _ => return None,
        }
    }
    Some(fd)
}

fn fd_meta(fd: &OwnedFd) -> Option<Metadata> {
    let dup = fd.try_clone().ok()?;
    File::from(dup).metadata().ok()
}

/// Owned by this user, 0700 or tighter, a directory.
fn private_dir(fd: &OwnedFd) -> Option<Identity> {
    fd_meta(fd)
        .filter(|m| private_fs::private_dir_ok(m, private_fs::uid()))
        .map(|m| Identity::of(&m))
}

fn mkdir_at(parent: &OwnedFd, name: &CStr) -> i32 {
    // SAFETY: valid descriptor and NUL-terminated name.
    if unsafe { libc::mkdirat(parent.as_raw_fd(), name.as_ptr(), 0o700) } == 0 {
        0
    } else {
        errno()
    }
}

/// What `name` in `parent` is now, without following a link.
fn stat_at(parent: &OwnedFd, name: &CStr) -> Option<libc::stat> {
    // SAFETY: zeroed stat is a valid out-parameter.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: valid descriptor, NUL-terminated name, valid buffer.
    let ok = unsafe {
        libc::fstatat(
            parent.as_raw_fd(),
            name.as_ptr(),
            &mut st,
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0;
    ok.then_some(st)
}

fn same(st: &libc::stat, id: Identity, kind: libc::mode_t) -> bool {
    (st.st_mode & libc::S_IFMT) == kind && st.st_dev as u64 == id.dev && st.st_ino == id.ino
}

/// Removes the empty folder `name` in `parent` if it is still `id`.
fn remove_empty_dir(parent: &OwnedFd, name: &CStr, id: Identity) {
    if stat_at(parent, name).is_some_and(|st| same(&st, id, libc::S_IFDIR)) {
        // SAFETY: valid descriptor and name; fails unless the folder is
        // empty.
        unsafe { libc::unlinkat(parent.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) };
    }
}

fn secs(time: std::io::Result<SystemTime>) -> i64 {
    time.ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

impl ExportDir {
    /// A fresh folder for one task under `project`, which must be an
    /// absolute path to a real folder reached without any link.
    pub fn create(project: &str) -> Result<Self, &'static str> {
        let project_path = Path::new(project);
        if !project_path.is_absolute() {
            return Err("project folder is not absolute");
        }
        let project_fd = open_dir_path(project_path)
            .ok_or("project folder unavailable, or reached through a link")?;
        let c_root = CString::new(ROOT_NAME).map_err(|_| "folder name")?;
        let made_root = match mkdir_at(&project_fd, &c_root) {
            0 => true,
            libc::EEXIST => false,
            _ => return Err("could not create the delivery folder"),
        };
        let root =
            open_dir_at(project_fd.as_raw_fd(), &c_root).ok_or("delivery folder unavailable")?;
        let root_id = private_dir(&root)
            .ok_or("the delivery folder must be yours, mode 0700, and not a link")?;
        let name = hex(&random::<16>()?);
        let c_name = CString::new(name.clone()).map_err(|_| "folder name")?;
        if mkdir_at(&root, &c_name) != 0 {
            return Err("could not create a fresh task folder");
        }
        let dir = open_dir_at(root.as_raw_fd(), &c_name).ok_or("task folder unavailable")?;
        let dir_meta = fd_meta(&dir).ok_or("task folder unavailable")?;
        let dir_id = private_dir(&dir).ok_or("task folder is not private")?;
        Ok(Self {
            project: project_fd,
            root,
            root_id,
            made_root,
            dir,
            dir_id,
            name: c_name,
            path: project_path.join(ROOT_NAME).join(name),
            created: secs(dir_meta.created()),
            owned: Vec::new(),
        })
    }

    /// Where Codex is told to save files.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Up to [`MAX_ENTRIES`] entries of the held folder, sorted, without
    /// `.` and `..`, and whether there were more.
    fn names(&self) -> (Vec<CString>, bool) {
        let Ok(dup) = self.dir.try_clone() else {
            return (Vec::new(), true);
        };
        let raw = dup.into_raw_fd();
        // SAFETY: on success fdopendir owns `raw` until closedir.
        let stream = unsafe { libc::fdopendir(raw) };
        if stream.is_null() {
            // SAFETY: still ours on failure; closed exactly once.
            unsafe { libc::close(raw) };
            return (Vec::new(), true);
        }
        // The duplicate shares the read position with earlier listings.
        // SAFETY: `stream` is a valid open directory stream.
        unsafe { libc::rewinddir(stream) };
        let mut names = Vec::new();
        let mut more = false;
        loop {
            // SAFETY: `stream` is a valid open directory stream.
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                break;
            }
            // SAFETY: d_name is NUL-terminated within the entry.
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if name.to_bytes() == b"." || name.to_bytes() == b".." {
                continue;
            }
            if names.len() == MAX_ENTRIES {
                more = true;
                break;
            }
            names.push(name.to_owned());
        }
        // SAFETY: closes the stream and its descriptor exactly once.
        unsafe { libc::closedir(stream) };
        names.sort();
        (names, more)
    }

    /// The files that may be sent, and why the others may not.
    pub fn collect(&mut self) -> Collected {
        let mut out = Collected::default();
        let mut total = 0u64;
        let (names, more) = self.names();
        for name in names {
            match self.read_one(&name, total, out.files.len()) {
                Ok(file) => {
                    total += file.bytes.len() as u64;
                    out.files.push(file);
                }
                Err(why) => out.skipped.push(why),
            }
        }
        if more {
            out.skipped.push(Skipped::TooMany);
        }
        out.skipped.sort();
        out
    }

    /// Opens `name` in the held folder without following links. A plain
    /// file of ours with one link, created in this folder after it was
    /// made, is ours to remove afterwards, whether or not it is sent; a
    /// file moved in from elsewhere keeps its older creation time and is
    /// left alone.
    fn open_plain(&mut self, name: &CStr) -> Result<(File, Metadata), Skipped> {
        let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
        // SAFETY: valid descriptor and NUL-terminated single-component name.
        let fd = unsafe { libc::openat(self.dir.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            return Err(if errno() == libc::ELOOP {
                Skipped::Link
            } else {
                Skipped::NotPlain
            });
        }
        // SAFETY: a fresh descriptor we own.
        let file = unsafe { File::from_raw_fd(fd) };
        let meta = file.metadata().map_err(|_| Skipped::NotPlain)?;
        if !meta.file_type().is_file() || meta.uid() != private_fs::uid() {
            return Err(Skipped::NotPlain);
        }
        if meta.nlink() != 1 {
            return Err(Skipped::Link);
        }
        // Allow for coarse timestamps; anything clearly older was made
        // before the task.
        if secs(meta.created()) < self.created - 1 || meta.mtime() < self.created - 1 {
            return Err(Skipped::Stale);
        }
        if !self.owned.iter().any(|o| o.name.as_c_str() == name) {
            self.owned.push(Owned {
                name: name.to_owned(),
                id: Identity::of(&meta),
            });
        }
        Ok((file, meta))
    }

    fn read_one(&mut self, name: &CStr, total: u64, accepted: usize) -> Result<Artifact, Skipped> {
        let (mut file, meta) = self.open_plain(name)?;
        let format = name
            .to_str()
            .ok()
            .filter(|n| name_ok(n))
            .and_then(Format::from_name)
            .ok_or(Skipped::Name)?;
        if accepted >= MAX_FILES {
            return Err(Skipped::TooMany);
        }
        let size = meta.len();
        if size == 0 {
            return Err(Skipped::Empty);
        }
        if size > MAX_MEDIA_BYTES as u64 || total + size > MAX_TOTAL_BYTES {
            return Err(Skipped::TooLarge);
        }
        let mut bytes = Vec::with_capacity(size as usize);
        (&mut file)
            .take(size + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Skipped::NotPlain)?;
        // Unchanged while it was read.
        let after = file.metadata().map_err(|_| Skipped::NotPlain)?;
        let unchanged = bytes.len() as u64 == size
            && after.len() == size
            && after.mtime() == meta.mtime()
            && after.mtime_nsec() == meta.mtime_nsec()
            && after.nlink() == 1
            && Identity::of(&after) == Identity::of(&meta);
        if !unchanged {
            return Err(Skipped::NotPlain);
        }
        format.content_ok(&bytes)?;
        Ok(Artifact { format, bytes })
    }

    /// Whether anything will stay in the task folder after cleanup: links,
    /// folders, files from before the task, or more than were looked at.
    pub fn leftovers(&self) -> bool {
        let (names, more) = self.names();
        more || names
            .iter()
            .any(|n| !self.owned.iter().any(|o| &o.name == n))
    }

    /// How many plain files the folder will remove.
    #[cfg(test)]
    fn owned_count(&self) -> usize {
        self.owned.len()
    }
}

/// `[A-Za-z0-9._-]{1,64}`, not hidden.
fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl Drop for ExportDir {
    fn drop(&mut self) {
        // Files a task saved but nothing collected (a failed task, access
        // that changed) are claimed the same careful way.
        for name in self.names().0 {
            let _ = self.open_plain(&name);
        }
        for file in &self.owned {
            if stat_at(&self.dir, &file.name)
                .is_some_and(|st| same(&st, file.id, libc::S_IFREG) && st.st_nlink == 1)
            {
                // SAFETY: valid descriptor and name; removes one file entry.
                unsafe { libc::unlinkat(self.dir.as_raw_fd(), file.name.as_ptr(), 0) };
            }
        }
        // Only if they are still the folders made here, and empty.
        remove_empty_dir(&self.root, &self.name, self.dir_id);
        if self.made_root {
            if let Ok(root) = CString::new(ROOT_NAME) {
                remove_empty_dir(&self.project, &root, self.root_id);
            }
        }
    }
}

#[cfg(test)]
mod tests;
