use super::matching_context;
use serde_json::{json, Value};

const OWNER: &str = "owner@im.wechat";
const BOT: &str = "abc123-im-bot";
const CHALLENGE: &str = "wx2gpt-0a1b2c3d";

fn msg() -> Value {
    json!({
        "from_user_id": OWNER,
        "to_user_id": "abc123@im.bot",
        "message_id": 7, "create_time_ms": 2000, "message_type": 1,
        "message_state": 2,
        "context_token": "ctx",
        "item_list": [{ "type": 1, "text_item": { "text": CHALLENGE } }]
    })
}

fn check(m: Value) -> Option<String> {
    matching_context(
        wx2gpt::wechat::select_new(&[m], OWNER, BOT, &|_| false, 2000, 1000),
        CHALLENGE,
    )
}

#[test]
fn accepts_correct_input() {
    assert_eq!(check(msg()).as_deref(), Some("ctx"));
    let mut m = msg();
    m["to_user_id"] = json!(BOT);
    assert!(check(m).is_some());
}

#[test]
fn rejects_wrong_sender_or_bot() {
    let mut m = msg();
    m["from_user_id"] = json!("someone@im.wechat");
    assert!(check(m).is_none());
    let mut m = msg();
    m["to_user_id"] = json!("other@im.bot");
    assert!(check(m).is_none());
}

#[test]
fn rejects_wrong_challenge() {
    for text in ["wx2gpt-ffffffff", " wx2gpt-0a1b2c3d", "wx2gpt-0A1B2C3D"] {
        let mut m = msg();
        m["item_list"][0]["text_item"]["text"] = json!(text);
        assert!(check(m).is_none());
    }
}

#[test]
fn rejects_group() {
    for key in ["group_id", "room_id"] {
        let mut m = msg();
        m[key] = json!("g1");
        assert!(check(m).is_none());
    }
}

#[test]
fn rejects_missing_context() {
    let mut m = msg();
    m.as_object_mut().unwrap().remove("context_token");
    assert!(check(m).is_none());
    let mut m = msg();
    m["context_token"] = json!("");
    assert!(check(m).is_none());
}

#[test]
fn rejects_other_shapes() {
    let mut m = msg();
    m["message_type"] = json!(2);
    assert!(check(m).is_none());
    let mut m = msg();
    m["message_state"] = json!(1);
    assert!(check(m).is_none());
    let mut m = msg();
    m["item_list"][0]["ref_msg"] = json!({ "title": "x" });
    assert!(check(m).is_none());
    let mut m = msg();
    let item = m["item_list"][0].clone();
    m["item_list"] = json!([item.clone(), item]);
    assert!(check(m).is_none());
}

#[test]
fn rejects_deleted_or_incomplete() {
    let mut m = msg();
    m["delete_time_ms"] = json!(0);
    m["item_list"][0]["is_completed"] = json!(true);
    assert!(check(m).is_some());
    let mut m = msg();
    m["delete_time_ms"] = json!(1700000000000u64);
    assert!(check(m).is_none());
    let mut m = msg();
    m["item_list"][0]["is_completed"] = json!(false);
    assert!(check(m).is_none());
}

#[test]
fn rejects_old_and_unidentified_challenges() {
    let mut m = msg();
    m["create_time_ms"] = json!(999);
    assert!(check(m).is_none());
    let mut m = msg();
    m.as_object_mut().unwrap().remove("message_id");
    assert!(check(m).is_none());
}
