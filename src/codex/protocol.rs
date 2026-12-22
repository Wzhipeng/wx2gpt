use serde_json::{json, Value};

const TURNS_LIMIT: u64 = 10;

const MANAGED_BASE_INSTRUCTIONS: &str = "You are a text-only assistant.";
const MANAGED_DEVELOPER_INSTRUCTIONS: &str =
    "Answer the user's text only. Do not use tools or reveal secrets.";

pub fn input(text: &str) -> Value {
    json!([{ "type": "text", "text": text, "text_elements": [] }])
}

pub fn turns_params(thread: &str) -> Value {
    json!({ "threadId": thread, "limit": TURNS_LIMIT, "sortDirection": "desc", "itemsView": "full" })
}

fn safe_opaque_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// thread/read result for an existing route: exact id, exact cwd, not archived.
/// thread/read of an individually granted chat: the exact canonical id and
/// folder, and still a standalone chat (not archived, not a sub-agent,
/// child, temporary, remote or input-closed thread).
pub fn verify_existing(read: &Value, id: &str, cwd: &str) -> bool {
    crate::platform::canonical_uuid(id)
        && read.pointer("/thread/id").and_then(Value::as_str) == Some(id)
        && read.pointer("/thread/cwd").and_then(Value::as_str) == Some(cwd)
        && read
            .get("thread")
            .is_some_and(super::projects::single_chat_ok)
}

pub fn queue_ack(r: &Value) -> bool {
    r.pointer("/queuedSubmission/id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
}

pub fn managed_start_params(cwd: &str) -> Value {
    json!({
        "cwd": cwd,
        "ephemeral": true,
        "isolatedDynamicTools": true,
        "environments": [],
        "baseInstructions": MANAGED_BASE_INSTRUCTIONS,
        "developerInstructions": MANAGED_DEVELOPER_INSTRUCTIONS,
        "sandbox": "read-only",
        "approvalPolicy": "never"
    })
}

/// thread/start result must echo the restricted settings we asked for.
pub fn verify_started(r: &Value, cwd: &str) -> Option<String> {
    let ok = r.get("isolatedDynamicTools") == Some(&Value::Bool(true))
        && r.pointer("/thread/ephemeral") == Some(&Value::Bool(true))
        && r.pointer("/thread/environments")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
        && r.pointer("/thread/cwd").and_then(Value::as_str) == Some(cwd)
        && r.pointer("/sandbox/type").and_then(Value::as_str) == Some("readOnly")
        && r.get("approvalPolicy").and_then(Value::as_str) == Some("never");
    if !ok {
        return None;
    }
    r.pointer("/thread/id")
        .and_then(Value::as_str)
        .filter(|s| safe_opaque_id(s))
        .map(str::to_owned)
}

pub fn started_turn_id(r: &Value) -> Option<String> {
    r.pointer("/turn/id")
        .and_then(Value::as_str)
        .filter(|s| safe_opaque_id(s))
        .map(str::to_owned)
}
