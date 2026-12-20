use super::{CallError, Connection, CALL_TIMEOUT};
use crate::{platform, redaction};
use serde_json::{json, Value};

const INDEX_PAGE_SIZE: u64 = 50;
const MAX_INDEX_PAGES: usize = 40;

pub fn is_archived(thread: &Value) -> bool {
    // Older local index entries omit this flag. Unexpected values do not grant access.
    !matches!(thread.get("archived"), None | Some(Value::Bool(false)))
}

/// Walks the local state-db thread index page by page. `visit` returns false
/// to stop. Returns whether the walk finished within the page budget.
pub fn list_index(
    conn: &Connection,
    mut visit: impl FnMut(&Value) -> bool,
) -> Result<bool, CallError> {
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_INDEX_PAGES {
        let mut params = json!({
            "useStateDbOnly": true,
            "modelProviders": [],
            "currentAccountOnly": true,
            "archived": false,
            "limit": INDEX_PAGE_SIZE
        });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = conn.call("thread/list", params, CALL_TIMEOUT)?;
        let data = page
            .get("data")
            .and_then(Value::as_array)
            .ok_or(CallError::Rpc)?;
        for t in data {
            if !visit(t) {
                return Ok(true);
            }
        }
        match page.get("nextCursor").and_then(Value::as_str) {
            Some(c) if !c.is_empty() => cursor = Some(c.to_owned()),
            _ => return Ok(true),
        }
    }
    Ok(false)
}

/// True only if the non-archived local index lists exactly this id with this cwd.
pub fn thread_in_index(conn: &Connection, id: &str, cwd: &str) -> Result<bool, CallError> {
    let mut found = false;
    list_index(conn, |t| {
        if index_entry_matches(t, id, cwd) {
            found = true;
            return false;
        }
        true
    })?;
    Ok(found)
}

pub(super) fn index_entry_matches(t: &Value, id: &str, cwd: &str) -> bool {
    t.get("id").and_then(Value::as_str) == Some(id)
        && t.get("cwd").and_then(Value::as_str) == Some(cwd)
        && !is_archived(t)
}

/// `wx2gpt inventory`: local, non-archived threads on the operator terminal
/// only. Titles come from thread names, never from prompt previews.
pub fn inventory() -> Result<(), String> {
    let conn = Connection::spawn(false).map_err(str::to_owned)?;
    println!("THREAD_ID\tCWD\tTITLE");
    let mut count = 0usize;
    let complete = list_index(&conn, |t| {
        if is_archived(t) {
            return true;
        }
        let id = t
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| platform::canonical_uuid(s))
            .unwrap_or("[invalid-id]");
        let cwd = t
            .get("cwd")
            .and_then(Value::as_str)
            .map(|s| redaction::terminal_safe(s, 200))
            .unwrap_or_default();
        let title = ["name", "title"]
            .iter()
            .find_map(|k| {
                t.get(*k)
                    .and_then(Value::as_str)
                    .filter(|s| !s.trim().is_empty())
            })
            .map(|s| redaction::terminal_safe(s, 80))
            .unwrap_or_default();
        println!("{id}\t{cwd}\t{title}");
        count += 1;
        true
    })
    .map_err(|_| "thread/list failed".to_owned())?;
    println!(
        "INVENTORY_END count={count}{}",
        if complete { "" } else { " truncated" }
    );
    Ok(())
}
