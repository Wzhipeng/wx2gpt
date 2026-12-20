//! Accept only the owner's exact challenge in an unquoted direct message.
use super::{nonempty, str_at};
use serde_json::Value;

const REJECT_MSG_FIELDS: [&str; 5] = ["group_id", "room_id", "delete_time_ms", "ref_msg", "quote"];
const REJECT_ITEM_FIELDS: [&str; 2] = ["ref_msg", "quote"];

pub(super) fn positive_id(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Number(n)) => n.as_u64().is_some_and(|n| n > 0),
        Some(Value::String(s)) => {
            !s.is_empty()
                && s.bytes().all(|b| b.is_ascii_digit())
                && s.parse::<u64>().is_ok_and(|n| n > 0)
        }
        _ => false,
    }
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

pub(super) fn accept(msg: &Value, owner: &str, bot: &str, expected: &str) -> Option<String> {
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
    let text = item.get("text_item")?;
    if item.get("type").and_then(Value::as_i64) != Some(1)
        || item.get("is_completed") == Some(&Value::Bool(false))
        || REJECT_ITEM_FIELDS
            .iter()
            .any(|k| truthy(item.get(*k)) || truthy(text.get(*k)))
        || str_at(text, "text") != Some(expected)
    {
        return None;
    }
    nonempty(msg, "context_token")
}
