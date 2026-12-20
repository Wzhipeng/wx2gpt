use std::fs::{self, File, Metadata};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{nonempty, str_at, Account, BASE, R};
use serde_json::Value;

const MAX_FILE: u64 = 1 << 20;

pub(super) fn load_account() -> R<Account> {
    let home = PathBuf::from(std::env::var_os("HOME").ok_or("home directory unavailable")?);
    let uid = fs::metadata(&home)
        .map_err(|_| "home directory unavailable")?
        .uid();
    let mut dir = home;
    for part in [".openclaw", "openclaw-weixin"] {
        dir.push(part);
        check_dir(&dir, uid)?;
    }
    let ids = read_json(&dir.join("accounts.json"), uid)?;
    let id = match ids.as_array().map(Vec::as_slice) {
        Some([Value::String(id)]) if safe_id(id) => id.clone(),
        _ => return Err("accounts.json must hold exactly one safe account id"),
    };
    let accounts = dir.join("accounts");
    check_dir(&accounts, uid)?;
    let config = read_json(&accounts.join(format!("{id}.json")), uid)?;
    let sync = read_json(&accounts.join(format!("{id}.sync.json")), uid)?;
    let token = nonempty(&config, "token").ok_or("account token missing")?;
    let owner = nonempty(&config, "userId").ok_or("account owner missing")?;
    if !base_ok(str_at(&config, "baseUrl").unwrap_or("")) {
        return Err("unexpected account baseUrl");
    }
    let cursor = nonempty(&sync, "get_updates_buf").ok_or("invalid sync cursor")?;
    Ok(Account {
        bot: id,
        owner,
        token,
        cursor,
    })
}

fn check_dir(path: &Path, uid: u32) -> R<()> {
    let meta = fs::symlink_metadata(path).map_err(|_| "openclaw directory unavailable")?;
    if !meta.file_type().is_dir() || meta.uid() != uid || meta.permissions().mode() & 0o077 != 0 {
        return Err("unsafe openclaw directory");
    }
    Ok(())
}

fn read_json(path: &Path, uid: u32) -> R<Value> {
    let before = fs::symlink_metadata(path).map_err(|_| "account file unavailable")?;
    if !private_file(&before, uid) {
        return Err("account files must be private regular files");
    }
    let file = File::open(path).map_err(|_| "account file unavailable")?;
    let after = file.metadata().map_err(|_| "account file unavailable")?;
    if !private_file(&after, uid) || after.dev() != before.dev() || after.ino() != before.ino() {
        return Err("account file changed while opening");
    }
    let mut buf = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut buf)
        .map_err(|_| "account file unreadable")?;
    if buf.len() as u64 > MAX_FILE {
        return Err("account file too large");
    }
    serde_json::from_slice(&buf).map_err(|_| "account file is not valid JSON")
}

fn private_file(meta: &Metadata, uid: u32) -> bool {
    meta.file_type().is_file()
        && meta.uid() == uid
        && meta.nlink() == 1
        && meta.permissions().mode() & 0o077 == 0
}

pub(super) fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn base_ok(url: &str) -> bool {
    url == BASE || url.strip_suffix('/') == Some(BASE)
}
