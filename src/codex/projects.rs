//! Codex projects, the local account identity and project-scoped threads.
//!
//! A project grant names one project UUID with exactly one canonical local
//! root. Threads qualify only if they sit in that exact root and either carry
//! the same project ID or, for legacy threads without one, the root belongs
//! to no other project. Everything is rechecked before each write.

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use std::time::Instant;

use super::inventory::LIST_WAIT;
use super::{is_archived, CallError, Connection, CALL_TIMEOUT};
use crate::{platform, redaction};

const PROJECT_PAGE: u64 = 100;
const MAX_PROJECT_PAGES: usize = 10;
const THREAD_PAGE: u64 = 50;
const MAX_THREAD_PAGES: usize = 20;
pub const MAX_TITLE_CHARS: usize = 40;

/// One project as reported by `project/list` or `project/read`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectInfo {
    pub id: String,
    /// Display name, single line and control free. Never used for access.
    pub name: String,
    pub roots: Vec<String>,
}

impl ProjectInfo {
    /// The only root, if there is exactly one and it is local, absolute and canonical.
    pub fn single_root(&self, canon: &dyn Fn(&str) -> Option<String>) -> Option<&str> {
        match self.roots.as_slice() {
            [root] if root.starts_with('/') && canon(root).as_deref() == Some(root.as_str()) => {
                Some(root)
            }
            _ => None,
        }
    }
}

fn project_id_ok(id: &str) -> bool {
    platform::canonical_uuid(id)
}

pub fn parse_project(v: &Value) -> Option<ProjectInfo> {
    let id = v.get("id")?.as_str().filter(|s| project_id_ok(s))?;
    let name = v
        .get("name")
        .and_then(Value::as_str)
        .and_then(|s| redaction::display_label(s, 40))
        .unwrap_or_default();
    let mut roots = Vec::new();
    for root in v.get("roots")?.as_array()? {
        // A root that is not a plain local path (remote host, environment...) is
        // kept as an unusable marker so the project counts as ambiguous.
        let path = root.get("path").and_then(Value::as_str);
        let remote = root
            .as_object()
            .is_some_and(|o| o.keys().any(|k| k != "path"));
        roots.push(match path {
            Some(p) if !remote => p.to_owned(),
            _ => String::new(),
        });
    }
    Some(ProjectInfo {
        id: id.to_owned(),
        name,
        roots,
    })
}

fn page_items(page: &Value) -> Option<&Vec<Value>> {
    ["data", "projects"]
        .iter()
        .find_map(|k| page.get(*k).and_then(Value::as_array))
}

/// All projects, or an error if the list cannot be read completely.
pub fn list_projects(conn: &Connection) -> Result<Vec<ProjectInfo>, CallError> {
    let mut out = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..MAX_PROJECT_PAGES {
        let mut params = json!({ "limit": PROJECT_PAGE });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = conn.call("project/list", params, CALL_TIMEOUT)?;
        let items = page_items(&page).ok_or(CallError::Rpc)?;
        // An unparsable project could hide an overlapping root. Fail closed.
        for p in items {
            out.push(parse_project(p).ok_or(CallError::Rpc)?);
        }
        // Only an explicit string continues and only null or absence ends.
        // Anything else could hide a project whose root overlaps ours.
        match page.get("nextCursor") {
            Some(Value::String(c)) if !c.is_empty() => cursor = Some(c.clone()),
            None | Some(Value::Null) => return Ok(out),
            _ => return Err(CallError::Rpc),
        }
    }
    Err(CallError::Rpc)
}

pub fn read_project(conn: &Connection, id: &str) -> Result<ProjectInfo, CallError> {
    let r = conn.call("project/read", json!({ "projectId": id }), CALL_TIMEOUT)?;
    r.get("project")
        .and_then(parse_project)
        .filter(|p| p.id == id)
        .ok_or(CallError::Rpc)
}

fn nested(a: &str, b: &str) -> bool {
    let inside = |child: &str, parent: &str| {
        child
            .strip_prefix(parent)
            .is_some_and(|rest| rest.starts_with('/') || parent == "/")
    };
    a == b || inside(a, b) || inside(b, a)
}

/// True if no other project root equals, contains or sits inside `root`.
/// A project is only used when this holds, which is also what makes a
/// legacy thread without a project ID attributable to it.
pub fn root_is_unique(projects: &[ProjectInfo], project_id: &str, root: &str) -> bool {
    projects
        .iter()
        .filter(|p| p.id != project_id)
        .flat_map(|p| p.roots.iter())
        .all(|other| !other.is_empty() && !nested(other, root))
        && projects.iter().filter(|p| p.id == project_id).count() == 1
}

/// Salted digest of the signed-in Codex user and workspace. No credential is read.
pub fn account_tag(read: &Value) -> Option<String> {
    let at = |ptr: &str| {
        [format!("/account{ptr}"), ptr.to_owned()]
            .iter()
            .find_map(|p| read.pointer(p).and_then(Value::as_str))
            .filter(|s| !s.is_empty() && s.len() <= 256)
            .map(str::to_owned)
    };
    // Both IDs are required: a user tag without a workspace must never
    // authorize another workspace of the same user.
    let user = at("/userId")?;
    let workspace = at("/workspaceRouting/chatgptAccountId")?;
    let mut h = Sha256::new();
    h.update(b"wx2gpt-codex-account-v1\0");
    h.update(user.as_bytes());
    h.update(b"\0");
    h.update(workspace.as_bytes());
    Some(platform::hex(&h.finalize()[..16]))
}

pub fn read_account_tag(conn: &Connection) -> Result<Option<String>, CallError> {
    let r = conn.call(
        "account/read",
        json!({ "refreshToken": false }),
        CALL_TIMEOUT,
    )?;
    Ok(account_tag(&r))
}

/// Local interactive sources. Subagent, remote and unknown sources are refused.
const LOCAL_SOURCES: [&str; 4] = ["vscode", "cli", "exec", "appServer"];

fn null_or_absent(t: &Value, key: &str) -> bool {
    matches!(t.get(key), None | Some(Value::Null))
}

/// Only plain local conversations that accept direct input qualify.
fn is_plain_local(t: &Value) -> bool {
    let source_ok = t
        .get("source")
        .and_then(Value::as_str)
        .is_some_and(|s| LOCAL_SOURCES.contains(&s));
    source_ok && is_standalone(t)
}

/// A top-level chat someone can type into: not a sub-agent or attached
/// child, not temporary, not remote and not closed to direct input.
fn is_standalone(t: &Value) -> bool {
    let environments_ok = match t.get("environments") {
        None | Some(Value::Null) => true,
        Some(Value::Array(a)) => a.is_empty(),
        Some(_) => false,
    };
    environments_ok
        && matches!(
            t.get("canAcceptDirectInput"),
            None | Some(Value::Null) | Some(Value::Bool(true))
        )
        && matches!(
            t.get("ephemeral"),
            None | Some(Value::Null) | Some(Value::Bool(false))
        )
        && null_or_absent(t, "attachedToThreadId")
        && null_or_absent(t, "parentThreadId")
}

/// A single chat that may be offered for an individual grant. Same rules as
/// project chats, except that older entries without a plain source still
/// qualify; a structured source (a spawned agent) does not.
pub fn single_chat_ok(t: &Value) -> bool {
    let source_ok = matches!(
        t.get("source"),
        None | Some(Value::Null) | Some(Value::String(_))
    );
    source_ok && !is_archived(t) && is_standalone(t)
}

/// A thread that may be addressed under a project grant. A thread without a
/// project ID counts as the project's only because the project's root was
/// verified to overlap no other project (`root_is_unique`).
pub fn project_thread_ok(t: &Value, project_id: &str, root: &str) -> bool {
    let id_ok = t
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(platform::canonical_uuid);
    let project_ok = match t.get("projectId") {
        Some(Value::String(p)) => p == project_id,
        None | Some(Value::Null) => true,
        Some(_) => false,
    };
    id_ok
        && project_ok
        && t.get("cwd").and_then(Value::as_str) == Some(root)
        && !is_archived(t)
        && is_plain_local(t)
}

/// Thread name for display only, never the prompt preview. The whole raw
/// name is screened before it is shortened.
pub fn safe_title(t: &Value) -> Option<String> {
    t.get("name")
        .and_then(Value::as_str)
        .and_then(|s| redaction::display_label(s, MAX_TITLE_CHARS))
}

/// Numbered lists show distinct labels so two equal titles are never confused.
pub fn disambiguate(titles: &mut [String]) {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for title in titles.iter_mut() {
        let n = seen.entry(title.clone()).or_insert(0);
        *n += 1;
        if *n > 1 {
            title.push_str(&format!(" ({n})"));
        }
    }
}

/// Whether the local index lists `id` in the project's folder as a thread
/// the project grant covers. Asks for that one ID (`includedThreadIds`)
/// and still checks every entry, in case a filter is ignored.
pub fn project_thread_listed(
    conn: &Connection,
    id: &str,
    project_id: &str,
    root: &str,
) -> Result<bool, CallError> {
    let mut seen = false;
    let mut listed = false;
    let filters = json!({ "includedThreadIds": [id], "cwd": root });
    let deadline = Instant::now() + LIST_WAIT;
    let complete = super::inventory::list_index_where(conn, &filters, deadline, |t| {
        if t.get("id").and_then(Value::as_str) == Some(id) {
            seen = true;
            listed = project_thread_ok(t, project_id, root);
            return false;
        }
        true
    })?;
    // Not seen in an incomplete walk is unknown, never "not listed".
    if !seen && !complete {
        return Err(CallError::Timeout);
    }
    Ok(listed)
}

/// Visits the current-account, non-archived threads in one exact folder
/// until `deadline`. Returns whether the walk is complete.
pub fn list_threads_in(
    conn: &Connection,
    cwd: &str,
    deadline: Instant,
    mut visit: impl FnMut(&Value) -> bool,
) -> Result<bool, CallError> {
    let mut stopped = false;
    let next = list_threads_window(conn, cwd, None, deadline, |t| {
        stopped = stopped || !visit(t);
        !stopped
    })?;
    Ok(stopped || next == Resume::End)
}

/// Where a folder listing continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resume {
    /// The folder was read to its end.
    End,
    /// More pages follow from this cursor.
    From(String),
}

/// Whole pages of one folder from `cursor`, so the listing can continue
/// later exactly where it stopped. `visit` sees every entry of each page
/// read and returns whether to read another page. Returns where the
/// listing goes on, also when the page budget or the time up to
/// `deadline` ran out (each page gets only the time left). Running out
/// before the first page is a timeout.
pub fn list_threads_window(
    conn: &Connection,
    cwd: &str,
    cursor: Option<&str>,
    deadline: Instant,
    mut visit: impl FnMut(&Value) -> bool,
) -> Result<Resume, CallError> {
    let start = cursor.map(str::to_owned);
    let mut cursor = start.clone();
    for _ in 0..MAX_THREAD_PAGES {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            // Pages were read: the next window starts where they ended.
            return match cursor.filter(|c| Some(c) != start.as_ref()) {
                Some(c) => Ok(Resume::From(c)),
                None => Err(CallError::Timeout),
            };
        }
        let mut params = json!({
            "cwd": cwd,
            "useStateDbOnly": true,
            "modelProviders": [],
            "currentAccountOnly": true,
            "archived": false,
            "limit": THREAD_PAGE
        });
        if let Some(c) = &cursor {
            params["cursor"] = json!(c);
        }
        let page = conn.call("thread/list", params, left.min(CALL_TIMEOUT))?;
        let data = page
            .get("data")
            .and_then(Value::as_array)
            .ok_or(CallError::Rpc)?;
        let mut more = true;
        for t in data {
            more = visit(t) && more;
        }
        match page.get("nextCursor").and_then(Value::as_str) {
            Some(c) if !c.is_empty() => {
                if !more {
                    return Ok(Resume::From(c.to_owned()));
                }
                cursor = Some(c.to_owned());
            }
            _ => return Ok(Resume::End),
        }
    }
    Ok(cursor.map_or(Resume::End, Resume::From))
}

/// A new durable conversation inside a granted project. The user's first
/// message is the first turn; there is never an empty conversation.
pub fn project_start_params(project_id: &str, root: &str) -> Value {
    json!({
        "cwd": root,
        "projectId": project_id,
        "ephemeral": false,
        "environments": [],
        "sandbox": "read-only",
        "approvalPolicy": "never"
    })
}

/// thread/start must echo the project, folder and restricted settings.
pub fn verify_project_started(r: &Value, project_id: &str, root: &str) -> Option<String> {
    let ok = r.pointer("/thread/ephemeral") == Some(&Value::Bool(false))
        && r.pointer("/thread/cwd").and_then(Value::as_str) == Some(root)
        && r.pointer("/thread/projectId").and_then(Value::as_str) == Some(project_id)
        && r.pointer("/sandbox/type").and_then(Value::as_str) == Some("readOnly")
        && r.get("approvalPolicy").and_then(Value::as_str) == Some("never");
    if !ok {
        return None;
    }
    r.pointer("/thread/id")
        .and_then(Value::as_str)
        .filter(|s| platform::canonical_uuid(s))
        .map(str::to_owned)
}

/// thread/read for a project thread: exact id, folder and project, not archived.
pub fn verify_project_thread(read: &Value, id: &str, project_id: &str, root: &str) -> bool {
    read.pointer("/thread/id").and_then(Value::as_str) == Some(id)
        && read
            .get("thread")
            .is_some_and(|t| project_thread_ok(t, project_id, root))
}

/// A short single-line title typed on the phone.
pub fn clean_title(text: &str) -> Option<String> {
    let t = text.trim();
    let ok = !t.is_empty()
        && t.chars().count() <= MAX_TITLE_CHARS
        && !t.chars().any(|c| c.is_control())
        && !t.starts_with('/')
        && redaction::label_is_clean(t);
    ok.then(|| t.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const P1: &str = "11111111-1111-4111-8111-111111111111";
    const P2: &str = "22222222-2222-4222-8222-222222222222";
    const T1: &str = "33333333-3333-4333-8333-333333333333";

    fn project(id: &str, roots: &[&str]) -> ProjectInfo {
        ProjectInfo {
            id: id.into(),
            name: "p".into(),
            roots: roots.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn parses_projects_and_rejects_remote_or_bad_ids() {
        let p =
            parse_project(&json!({"id":P1,"name":"Web\napp","roots":[{"path":"/w/a"}]})).unwrap();
        assert_eq!(p.name, "Web app");
        assert_eq!(p.roots, ["/w/a"]);
        let canon = |s: &str| (s == "/w/a").then(|| s.to_owned());
        assert_eq!(p.single_root(&canon), Some("/w/a"));
        assert!(parse_project(&json!({"id":"x","roots":[]})).is_none());
        let remote = parse_project(&json!({"id":P1,"roots":[{"path":"/w/a","host":"h"}]})).unwrap();
        assert_eq!(remote.single_root(&canon), None);
        let two = project(P1, &["/w/a", "/w/b"]);
        assert_eq!(two.single_root(&canon), None);
        let moved = project(P1, &["/w/old"]);
        assert_eq!(moved.single_root(&canon), None);
    }

    #[test]
    fn legacy_roots_must_be_unique_and_not_nested() {
        let list = vec![project(P1, &["/w/a"]), project(P2, &["/w/b"])];
        assert!(root_is_unique(&list, P1, "/w/a"));
        for other in ["/w/a", "/w/a/sub", "/w", "/"] {
            let list = vec![project(P1, &["/w/a"]), project(P2, &[other])];
            assert!(!root_is_unique(&list, P1, "/w/a"), "{other}");
        }
        let list = vec![project(P1, &["/w/a"]), project(P2, &["/w/ab"])];
        assert!(root_is_unique(&list, P1, "/w/a"));
        let list = vec![project(P1, &["/w/a"]), project(P2, &[""])];
        assert!(!root_is_unique(&list, P1, "/w/a"));
        assert!(!root_is_unique(&[], P1, "/w/a"));
    }

    #[test]
    fn thread_scope_rules() {
        let base = json!({"id":T1,"cwd":"/w/a","projectId":P1,"source":"vscode",
            "canAcceptDirectInput":null,"ephemeral":false,"attachedToThreadId":null,
            "parentThreadId":null,"environments":null});
        assert!(project_thread_ok(&base, P1, "/w/a"));
        // The shape of the real legacy conversations on the reviewer's Mac.
        let legacy = json!({"id":T1,"cwd":"/w/a","projectId":null,"source":"vscode",
            "canAcceptDirectInput":null,"ephemeral":false});
        assert!(project_thread_ok(&legacy, P1, "/w/a"));
        let mut t = base.clone();
        t["projectId"] = json!(P2);
        assert!(!project_thread_ok(&t, P1, "/w/a"));
        t["projectId"] = json!(7);
        assert!(!project_thread_ok(&t, P1, "/w/a"));
        for (k, v) in [
            ("cwd", json!("/w/a/sub")),
            ("archived", json!(true)),
            ("source", json!({"subagent":{}})),
            ("source", json!("subagent_review")),
            ("source", json!("remote")),
            ("source", Value::Null),
            ("canAcceptDirectInput", json!(false)),
            ("canAcceptDirectInput", json!("yes")),
            ("ephemeral", json!(true)),
            ("attachedToThreadId", json!(T1)),
            ("parentThreadId", json!(T1)),
            ("environments", json!([{"id":"cloud"}])),
            ("id", json!("not-a-uuid")),
        ] {
            let mut t = base.clone();
            t[k] = v;
            assert!(!project_thread_ok(&t, P1, "/w/a"), "{k}");
        }
    }

    #[test]
    fn account_tag_needs_a_user_and_separates_workspaces() {
        let a = account_tag(
            &json!({"account":{"userId":"u1","workspaceRouting":{"chatgptAccountId":"w1"}}}),
        )
        .unwrap();
        let b = account_tag(&json!({"userId":"u1","workspaceRouting":{"chatgptAccountId":"w2"}}))
            .unwrap();
        assert_ne!(a, b);
        assert_eq!(
            account_tag(&json!({"userId":"u1","workspaceRouting":{"chatgptAccountId":"w1"}})),
            Some(a.clone())
        );
        assert!(!a.contains("u1"));
        assert!(account_tag(&json!({"account":{"type":"chatgpt"}})).is_none());
        assert!(account_tag(&json!({"userId":"u1"})).is_none());
        assert!(
            account_tag(&json!({"userId":"u1","workspaceRouting":{"chatgptAccountId":""}}))
                .is_none()
        );
    }

    #[test]
    fn creation_must_echo_project_and_restrictions() {
        let ok = json!({"thread":{"id":T1,"cwd":"/w/a","projectId":P1,"ephemeral":false},
            "sandbox":{"type":"readOnly"},"approvalPolicy":"never"});
        assert_eq!(verify_project_started(&ok, P1, "/w/a").as_deref(), Some(T1));
        for (ptr, v) in [
            ("/thread/projectId", json!(P2)),
            ("/thread/ephemeral", json!(true)),
            ("/thread/cwd", json!("/w")),
            ("/sandbox/type", json!("workspaceWrite")),
            ("/approvalPolicy", json!("onRequest")),
        ] {
            let mut bad = ok.clone();
            *bad.pointer_mut(ptr).unwrap() = v;
            assert!(verify_project_started(&bad, P1, "/w/a").is_none(), "{ptr}");
        }
        let params = project_start_params(P1, "/w/a");
        assert_eq!(params["sandbox"], "read-only");
        assert_eq!(params["ephemeral"], false);
    }

    #[test]
    fn titles_are_short_and_safe() {
        assert_eq!(
            clean_title("  Release notes "),
            Some("Release notes".into())
        );
        assert!(clean_title("").is_none());
        assert!(clean_title("/stop").is_none());
        assert!(clean_title(&"x".repeat(41)).is_none());
        assert!(clean_title("a\u{7}b").is_none());
        assert!(clean_title("token: abc").is_none());
        assert_eq!(
            safe_title(&json!({"name":"A\nB","preview":"secret"})).as_deref(),
            Some("A B")
        );
        assert!(safe_title(&json!({"preview":"secret"})).is_none());
        // A credential straddling the display limit is caught on the raw title.
        let long = format!("{} token: abcdef", "x".repeat(MAX_TITLE_CHARS - 3));
        assert!(safe_title(&json!({ "name": long })).is_none());
        assert_eq!(
            safe_title(&json!({"name":"Fix /Users/me/app"})).as_deref(),
            Some("Fix [path]")
        );
        assert!(clean_title("see /Users/me/app").is_none());
        let mut titles = vec!["A".to_owned(), "B".to_owned(), "A".to_owned()];
        disambiguate(&mut titles);
        assert_eq!(titles, ["A", "B", "A (2)"]);
    }

    #[test]
    fn single_chats_skip_children_and_temporary_threads() {
        let base = json!({"id": "x", "cwd": "/w/app"});
        assert!(
            single_chat_ok(&base),
            "older entries without flags still qualify"
        );
        assert!(single_chat_ok(&json!({"source": "vscode"})));
        assert!(single_chat_ok(&json!({"source": "unknown-host"})));
        for bad in [
            json!({"parentThreadId": "p"}),
            json!({"attachedToThreadId": "p"}),
            json!({"ephemeral": true}),
            json!({"canAcceptDirectInput": false}),
            json!({"environments": [{"id": "remote"}]}),
            json!({"source": {"subAgent": {"parent": "p"}}}),
            json!({"archived": true}),
        ] {
            assert!(!single_chat_ok(&bad), "{bad}");
        }
    }
}
