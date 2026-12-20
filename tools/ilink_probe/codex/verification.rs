//! Check exact fixture identity and attribute final answers to new turns.
use super::{canonical_uuid, FIXTURE_CWD};
use serde_json::Value;
use std::collections::HashSet;

pub(super) fn fixture_ok(result: &Value, id: &str, name: &str, seed: &str) -> bool {
    let field = |k: &str| {
        result
            .pointer(&format!("/thread/{k}"))
            .and_then(Value::as_str)
    };
    field("id") == Some(id)
        && field("cwd") == Some(FIXTURE_CWD)
        && field("name") == Some(name)
        && field("preview").is_some_and(|p| p.contains(seed))
}

pub(super) fn queue_empty(result: &Value) -> bool {
    result
        .get("data")
        .and_then(Value::as_array)
        .is_some_and(Vec::is_empty)
}

fn turns(list: &Value) -> Option<&Vec<Value>> {
    list.get("data").and_then(Value::as_array)
}

fn turn_id(turn: &Value) -> Option<&str> {
    turn.get("id").and_then(Value::as_str)
}

/// Id of the newest turn, only if it is completed.
pub(super) fn latest_completed(list: &Value) -> Option<&str> {
    let latest = turns(list)?.first()?;
    if latest.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    turn_id(latest).filter(|id| canonical_uuid(id))
}

pub(super) fn turn_ids(list: &Value) -> Option<HashSet<String>> {
    turns(list)?
        .iter()
        .map(|t| turn_id(t).map(str::to_owned))
        .collect()
}

/// The single final-answer agent message of a completed turn.
pub(super) fn final_answer(turn: &Value) -> Option<&str> {
    if turn.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    let finals: Vec<&Value> = turn
        .get("items")?
        .as_array()?
        .iter()
        .filter(|i| {
            i.get("type").and_then(Value::as_str) == Some("agentMessage")
                && i.get("phase").and_then(Value::as_str) == Some("final_answer")
        })
        .collect();
    match finals.as_slice() {
        [only] => only.get("text").and_then(Value::as_str),
        _ => None,
    }
}

/// True only when a completed turn newer than `anchor` (descending list), and
/// absent from the preflight snapshot, has exactly `expected` as final answer.
/// The anchor may show any status, including interrupted.
pub(super) fn new_turn_verified(
    list: &Value,
    anchor: &str,
    known: &HashSet<String>,
    expected: &str,
) -> bool {
    let Some(data) = turns(list) else {
        return false;
    };
    let Some(pos) = data.iter().position(|t| turn_id(t) == Some(anchor)) else {
        return false;
    };
    data[..pos].iter().any(|t| {
        turn_id(t).is_some_and(|id| id != anchor && !known.contains(id))
            && final_answer(t) == Some(expected)
    })
}
