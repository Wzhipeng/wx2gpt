//! A task's file changes as one unified diff, built only from what Codex
//! reported for exactly that turn: its completed `fileChange` items from
//! `thread/turns/list` (`itemsView: "full"`). The working tree is never
//! read, so edits made by shell commands, binary files and changes from
//! other turns are not included; the summary says so.
//!
//! Codex reports an added or deleted file's raw body and an update as a
//! hunk (`@@ -1 +1 @@`). Paths may be absolute; they are made relative to
//! the project root, and a path outside it refuses the whole diff rather
//! than leaving part of it out.

use std::fmt::Write as _;

use serde_json::Value;

/// At most this much diff text is sent; a larger one is refused, never cut.
pub const MAX_PATCH_BYTES: usize = 1024 * 1024;
/// At most this many changed files.
pub const MAX_FILES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Add,
    Delete,
    Update,
    Move { to: String },
}

/// One file in the patch, for the summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStat {
    pub path: String,
    pub kind: Kind,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    /// UTF-8 unified diff with `a/` and `b/` prefixes.
    pub text: String,
    pub files: Vec<FileStat>,
    /// Some reported changes were not completed (failed, declined or still
    /// running), so the diff covers only part of what the task attempted.
    pub partial: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Codex reported no completed file changes for the turn.
    Empty,
    /// A reported path is outside the project or not a plain relative path.
    OutsideProject,
    /// The report does not have the expected shape.
    Unreadable,
    /// Larger than [`MAX_PATCH_BYTES`] or [`MAX_FILES`].
    TooLarge,
    /// A changed file is one that holds credentials by convention
    /// (`.env`, a private key), so the diff is not sent at all.
    SensitiveFile,
}

/// File names whose contents are credentials by convention.
fn sensitive_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    const NAMES: [&str; 10] = [
        ".env",
        ".netrc",
        ".npmrc",
        ".pypirc",
        ".pgpass",
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "credentials",
    ];
    const SUFFIXES: [&str; 7] = [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks", ".ppk"];
    NAMES.contains(&name.as_str())
        || name.starts_with(".env.")
        || SUFFIXES.iter().any(|s| name.ends_with(s))
}

/// The patch for one turn object (an entry of `thread/turns/list`'s
/// `data`), with paths relative to `root`.
pub fn patch_for_turn(turn: &Value, root: &str) -> Result<Patch, Refusal> {
    let items = turn
        .get("items")
        .and_then(Value::as_array)
        .ok_or(Refusal::Unreadable)?;
    let mut text = String::new();
    let mut files = Vec::new();
    let mut partial = false;
    for item in items {
        if item.get("type").and_then(Value::as_str) != Some("fileChange") {
            continue;
        }
        if item.get("status").and_then(Value::as_str) != Some("completed") {
            partial = true;
            continue;
        }
        let changes = item
            .get("changes")
            .and_then(Value::as_array)
            .ok_or(Refusal::Unreadable)?;
        for change in changes {
            let stat = append_change(&mut text, change, root)?;
            files.push(stat);
            if files.len() > MAX_FILES || text.len() > MAX_PATCH_BYTES {
                return Err(Refusal::TooLarge);
            }
        }
    }
    if files.is_empty() {
        return Err(Refusal::Empty);
    }
    Ok(Patch {
        text,
        files,
        partial,
    })
}

fn append_change(out: &mut String, change: &Value, root: &str) -> Result<FileStat, Refusal> {
    let path = relative(
        change
            .get("path")
            .and_then(Value::as_str)
            .ok_or(Refusal::Unreadable)?,
        root,
    )?;
    let body = change
        .get("diff")
        .and_then(Value::as_str)
        .ok_or(Refusal::Unreadable)?;
    if body.len() > MAX_PATCH_BYTES {
        return Err(Refusal::TooLarge);
    }
    let kind_value = change.get("kind").ok_or(Refusal::Unreadable)?;
    // `{"type":"update","move_path":...}` or `"update"`; both spellings of
    // the move target are accepted.
    let kind_name = kind_value
        .as_str()
        .or_else(|| kind_value.get("type").and_then(Value::as_str))
        .ok_or(Refusal::Unreadable)?;
    let raw_move = ["move_path", "movePath"]
        .iter()
        .find_map(|k| kind_value.get(k).and_then(Value::as_str));
    let move_to = raw_move.map(|to| relative(to, root)).transpose()?;
    let body = match raw_move {
        Some(raw) => without_move_trailer(body, raw),
        None => body,
    };
    let kind = match (kind_name, move_to) {
        ("add", None) => Kind::Add,
        ("delete", None) => Kind::Delete,
        ("update", None) => Kind::Update,
        ("update", Some(to)) => Kind::Move { to },
        _ => return Err(Refusal::Unreadable),
    };
    let target = match &kind {
        Kind::Move { to } => to.as_str(),
        _ => path.as_str(),
    };
    if sensitive_file(&path) || sensitive_file(target) {
        return Err(Refusal::SensitiveFile);
    }
    let (added, removed) = match &kind {
        Kind::Add => {
            let _ = writeln!(out, "diff --git a/{path} b/{path}");
            out.push_str("new file mode 100644\n--- /dev/null\n");
            let _ = writeln!(out, "+++ b/{path}");
            (raw_hunk(out, body, '+'), 0)
        }
        Kind::Delete => {
            let _ = writeln!(out, "diff --git a/{path} b/{path}");
            out.push_str("deleted file mode 100644\n");
            let _ = writeln!(out, "--- a/{path}\n+++ /dev/null");
            (0, raw_hunk(out, body, '-'))
        }
        Kind::Update | Kind::Move { .. } => {
            let to = match &kind {
                Kind::Move { to } => to.as_str(),
                _ => path.as_str(),
            };
            let _ = writeln!(out, "diff --git a/{path} b/{to}");
            if to != path {
                let _ = writeln!(out, "rename from {path}\nrename to {to}");
            }
            update_hunks(out, body, &path, to)?
        }
    };
    Ok(FileStat {
        path,
        kind,
        added,
        removed,
    })
}

/// Codex follows a move's hunks with `\n\nMoved to: <destination>`, the
/// destination exactly as in `move_path`. Only that exact trailer is
/// removed; anything else stays and makes the hunk unreadable.
fn without_move_trailer<'a>(body: &'a str, raw_dest: &str) -> &'a str {
    let line = format!("Moved to: {raw_dest}");
    if body == line {
        return "";
    }
    body.strip_suffix(line.as_str())
        .and_then(|rest| rest.strip_suffix("\n\n"))
        .map_or(body, |hunks| {
            // The hunks keep their own final newline.
            if hunks.is_empty() || hunks.ends_with('\n') {
                hunks
            } else {
                body
            }
        })
}

/// A whole added or deleted body as one hunk; returns the line count.
fn raw_hunk(out: &mut String, body: &str, sign: char) -> usize {
    if body.is_empty() {
        return 0;
    }
    let n = body.split_inclusive('\n').count();
    let range = if n == 1 {
        "1".to_owned()
    } else {
        format!("1,{n}")
    };
    if sign == '+' {
        let _ = writeln!(out, "@@ -0,0 +{range} @@");
    } else {
        let _ = writeln!(out, "@@ -{range} +0,0 @@");
    }
    for line in body.split_inclusive('\n') {
        out.push(sign);
        out.push_str(line);
    }
    if !body.ends_with('\n') {
        out.push_str("\n\\ No newline at end of file\n");
    }
    n
}

/// An update's hunks under our own file headers. Any git-style headers
/// Codex put first (`diff --git`, `rename from`, `---`/`+++` with absolute
/// paths, …) are dropped; a body of headers only is a pure rename.
/// Returns added and removed line counts.
fn update_hunks(
    out: &mut String,
    body: &str,
    from: &str,
    to: &str,
) -> Result<(usize, usize), Refusal> {
    if body.is_empty() {
        // A pure rename.
        return Ok((0, 0));
    }
    const HEADERS: [&str; 10] = [
        "diff --git ",
        "index ",
        "similarity index ",
        "dissimilarity index ",
        "rename from ",
        "rename to ",
        "old mode ",
        "new mode ",
        "--- ",
        "+++ ",
    ];
    let mut lines = body.split_inclusive('\n').peekable();
    while lines
        .peek()
        .is_some_and(|l| HEADERS.iter().any(|h| l.starts_with(h)))
    {
        lines.next();
    }
    let Some(first) = lines.peek() else {
        return Ok((0, 0));
    };
    if !first.starts_with("@@") {
        return Err(Refusal::Unreadable);
    }
    let _ = writeln!(out, "--- a/{from}\n+++ b/{to}");
    let (mut added, mut removed) = (0, 0);
    for line in lines {
        match line.as_bytes().first() {
            Some(b'+') => added += 1,
            Some(b'-') => removed += 1,
            Some(b' ' | b'@' | b'\\') | Some(b'\n') => {}
            _ => return Err(Refusal::Unreadable),
        }
        out.push_str(line);
    }
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok((added, removed))
}

/// A reported path relative to `root`: absolute paths must lie inside it;
/// relative ones must not climb out. No control characters.
fn relative(path: &str, root: &str) -> Result<String, Refusal> {
    let root = root.trim_end_matches('/');
    let rel = if path.starts_with('/') {
        path.strip_prefix(root)
            .and_then(|r| r.strip_prefix('/'))
            .ok_or(Refusal::OutsideProject)?
    } else {
        path
    };
    let clean = !rel.is_empty()
        && !rel.chars().any(char::is_control)
        && rel
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if clean {
        Ok(rel.to_owned())
    } else {
        Err(Refusal::OutsideProject)
    }
}

/// The completed turn among `list` (a `thread/turns/list` result) whose
/// only user message carried `client_id`: exactly one such turn, or none,
/// as [`crate::codex::correlate`] requires.
pub fn turn_with_client_id<'a>(list: &'a Value, client_id: &str) -> Option<&'a Value> {
    let turns = list.get("data").and_then(Value::as_array)?;
    let user_messages = |turn: &'a Value| {
        turn.get("items")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|i| i.get("type").and_then(Value::as_str) == Some("userMessage"))
    };
    let mut matched = turns.iter().filter(|turn| {
        user_messages(turn).any(|i| i.get("clientId").and_then(Value::as_str) == Some(client_id))
    });
    let turn = matched.next()?;
    let single = matched.next().is_none() && user_messages(turn).count() == 1;
    let completed = turn.get("status").and_then(Value::as_str) == Some("completed");
    (single && completed).then_some(turn)
}

#[cfg(test)]
mod tests;
