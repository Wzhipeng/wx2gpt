use super::checkpoint;
use super::http::{positive_u64, str_at};
use serde_json::Value;

pub const MAX_INBOUND_TEXT: usize = 4000;
pub const FRESH_WINDOW_MS: u64 = 120_000;
pub const FUTURE_SKEW_MS: u64 = 30_000;

const REJECT_MSG_FIELDS: [&str; 5] = ["group_id", "room_id", "delete_time_ms", "ref_msg", "quote"];
const REJECT_ITEM_FIELDS: [&str; 2] = ["ref_msg", "quote"];

/// A validated direct message from the owner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbound {
    pub message_id: u64,
    pub create_ms: u64,
    pub text: String,
    pub incoming: Option<super::Incoming>,
    pub oversize: bool,
    pub context: String,
}

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

fn to_bot(to: &str, bot: &str) -> bool {
    to == bot
        || bot
            .strip_suffix("-im-bot")
            .is_some_and(|p| to.strip_suffix("@im.bot") == Some(p))
}

/// Strict owner/bot, finalized, undeleted, unquoted, single direct message with context.
pub fn parse_inbound(msg: &Value, owner: &str, bot: &str) -> Option<Inbound> {
    if str_at(msg, "from_user_id") != Some(owner) || !to_bot(str_at(msg, "to_user_id")?, bot) {
        return None;
    }
    if msg.get("message_type").and_then(Value::as_i64) != Some(1)
        || msg.get("message_state").and_then(Value::as_i64) != Some(2)
        || REJECT_MSG_FIELDS.iter().any(|k| truthy(msg.get(*k)))
    {
        return None;
    }
    let [item] = msg.get("item_list")?.as_array()?.as_slice() else {
        return None;
    };
    let kind = item.get("type")?.as_u64()?;
    let field = match kind {
        1 => "text_item",
        2 => "image_item",
        3 => "voice_item",
        4 => "file_item",
        5 => "video_item",
        _ => return None,
    };
    let data = item.get(field).filter(|v| v.is_object())?;
    if [
        "text_item",
        "voice_item",
        "image_item",
        "file_item",
        "video_item",
    ]
    .iter()
    .any(|f| *f != field && truthy(item.get(*f)))
        || item.get("is_completed").is_some_and(|v| v != true)
        || REJECT_ITEM_FIELDS
            .iter()
            .any(|k| truthy(item.get(*k)) || truthy(data.get(*k)))
    {
        return None;
    }
    let incoming = (kind != 1).then(|| super::Incoming::parse(kind, data));
    let raw = if kind == 1 { str_at(data, "text")? } else { "" };
    if kind == 1 && raw.trim().is_empty() {
        return None;
    }
    let oversize = raw.len() > MAX_INBOUND_TEXT;
    Some(Inbound {
        message_id: positive_u64(msg.get("message_id"))?,
        create_ms: positive_u64(msg.get("create_time_ms"))?,
        text: if oversize {
            String::new()
        } else {
            raw.to_owned()
        },
        incoming,
        oversize,
        context: str_at(msg, "context_token")
            .filter(|value| !value.trim().is_empty() && value.len() <= 16 * 1024)?
            .to_owned(),
    })
}

/// Recent (<= 120 s), not from the future, and not created before process
/// start (so a restart, even with another config dir, cannot replay inputs).
pub fn fresh(create_ms: u64, now: u64, started: u64) -> bool {
    create_ms >= started
        && create_ms <= now.saturating_add(FUTURE_SKEW_MS)
        && now.saturating_sub(create_ms) <= FRESH_WINDOW_MS
}

/// Valid, fresh, unclaimed messages of one poll batch with their dedup keys.
pub fn select_new(
    msgs: &[Value],
    owner: &str,
    bot: &str,
    claimed: &dyn Fn(&str) -> bool,
    now: u64,
    started: u64,
) -> Vec<(String, Inbound)> {
    let mut out: Vec<(String, Inbound)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for m in msgs {
        let Some(inb) = parse_inbound(m, owner, bot) else {
            continue;
        };
        if !fresh(inb.create_ms, now, started) {
            continue;
        }
        let key = checkpoint::message_key(bot, inb.message_id);
        if claimed(&key) || !seen.insert(inb.message_id) {
            continue;
        }
        out.push((key, inb));
    }
    out
}
