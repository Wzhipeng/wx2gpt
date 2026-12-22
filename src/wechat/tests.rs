use super::account::{base_ok, normalize_bot_id, safe_id};
use super::checkpoint;
use super::http::{business_ok, positive_u64, BASE};
use super::inbound::{parse_inbound, FRESH_WINDOW_MS, FUTURE_SKEW_MS};
use serde_json::{json, Value};

use super::*;

#[test]
fn authorization_header_is_sensitive() {
    let account = Account::new(BOT.into(), OWNER.into(), "fixture".into(), String::new()).unwrap();
    let value = account.authorization().unwrap();
    assert!(value.is_sensitive());
    assert_eq!(value, "Bearer fixture");
}

const OWNER: &str = "owner@im.wechat";
const BOT: &str = "abc123-im-bot";
const NOW: u64 = 1_800_000_000_000;

fn msg(id: u64, text: &str) -> Value {
    json!({
        "from_user_id": OWNER,
        "to_user_id": "abc123@im.bot",
        "message_type": 1,
        "message_state": 2,
        "message_id": id,
        "create_time_ms": NOW - 1000,
        "context_token": "ctx",
        "item_list": [{ "type": 1, "text_item": { "text": text } }]
    })
}

#[test]
fn inbound_validation() {
    let ok = parse_inbound(&msg(7, "/help"), OWNER, BOT).unwrap();
    assert_eq!(
        (ok.message_id, ok.text.as_str(), ok.context.as_str()),
        (7, "/help", "ctx")
    );
    let mut m = msg(7, "x");
    m["message_id"] = json!("18446744073709551615");
    assert!(parse_inbound(&m, OWNER, BOT).is_some());
    for (key, val) in [
        ("from_user_id", json!("x@im.wechat")),
        ("to_user_id", json!("other@im.bot")),
        ("message_type", json!(2)),
        ("message_state", json!(1)),
        ("group_id", json!("g")),
        ("delete_time_ms", json!(1)),
        ("message_id", json!(0)),
        ("message_id", json!("-1")),
        ("create_time_ms", json!(null)),
        ("context_token", json!("")),
    ] {
        let mut m = msg(7, "x");
        m[key] = val;
        assert!(parse_inbound(&m, OWNER, BOT).is_none(), "{key}");
    }
    let mut m = msg(7, "x");
    m["item_list"][0]["ref_msg"] = json!({ "t": 1 });
    assert!(parse_inbound(&m, OWNER, BOT).is_none());
    let big = parse_inbound(&msg(7, &"x".repeat(MAX_INBOUND_TEXT + 1)), OWNER, BOT).unwrap();
    assert!(big.oversize && big.text.is_empty());
}

#[test]
fn freshness_and_dedup() {
    let started = NOW - 10_000;
    assert!(fresh(NOW - 1000, NOW, started));
    assert!(fresh(started, NOW, started));
    assert!(!fresh(started - 1, NOW, started));
    assert!(!fresh(NOW - FRESH_WINDOW_MS - 1, NOW, 0));
    assert!(!fresh(NOW + FUTURE_SKEW_MS + 1, NOW, started));
    assert!(!fresh(u64::MAX, NOW, started));
    assert!(fresh(u64::MAX - 1, u64::MAX, 0));

    let claimed_key = checkpoint::message_key(BOT, 1);
    let claimed = |k: &str| k == claimed_key;
    let mut stale = msg(4, "old");
    stale["create_time_ms"] = json!(started - 60_000);
    let batch = [msg(1, "a"), msg(2, "b"), msg(2, "b again"), stale];
    let out = select_new(&batch, OWNER, BOT, &claimed, NOW, started);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].1.message_id, 2);
    assert_eq!(out[0].0, checkpoint::message_key(BOT, 2));
}

#[test]
fn desktop_binding_fields() {
    assert_eq!(
        normalize_bot_id("abc@im.bot").as_deref(),
        Some("abc-im-bot")
    );
    assert_eq!(
        normalize_bot_id("abc-im-bot").as_deref(),
        Some("abc-im-bot")
    );
    assert_eq!(normalize_bot_id("a b@im.bot"), None);
    assert_eq!(normalize_bot_id("../x"), None);
    assert!(token_ok("abc.DEF-123:xyz") && !token_ok("") && !token_ok("a b") && !token_ok("a\nb"));
    let a = Account::new(
        "b-im-bot".into(),
        "o@im.wechat".into(),
        "t0k".into(),
        String::new(),
    )
    .unwrap();
    assert_eq!(a.initial_cursor, "");
    assert!(Account::new("b-im-bot".into(), " ".into(), "t".into(), String::new()).is_err());
    assert!(Account::new(
        "b-im-bot".into(),
        "o".into(),
        "bad token".into(),
        String::new()
    )
    .is_err());
}

#[test]
fn ids_and_base() {
    assert!(safe_id("abc_1-x") && !safe_id("../x") && !safe_id(""));
    assert!(base_ok(BASE) && base_ok("https://ilinkai.weixin.qq.com/"));
    assert!(!base_ok("https://ilinkai.weixin.qq.com.evil"));
    assert!(business_ok(&json!({ "ret": 0 })) && !business_ok(&json!([])));
    assert_eq!(positive_u64(Some(&json!(u64::MAX))), Some(u64::MAX));
    assert_eq!(positive_u64(Some(&json!("18446744073709551616"))), None);
}

#[test]
fn validates_message_id() {
    let positive_id = |v: Option<&Value>| positive_u64(v).is_some();
    assert!(positive_id(Some(&json!(1))));
    assert!(positive_id(Some(&json!("42"))));
    assert!(positive_id(Some(&json!(u64::MAX))));
    assert!(positive_id(Some(&json!(u64::MAX.to_string()))));
    for bad in [
        json!(0),
        json!("0"),
        json!(-1),
        json!("-1"),
        json!(1.5),
        json!("abc"),
        json!("12a"),
        json!(" 1"),
        json!(""),
        json!("18446744073709551616"),
        json!(null),
    ] {
        assert!(!positive_id(Some(&bad)), "{bad}");
    }
    assert!(!positive_id(None));
}

#[test]
fn business_ok_requires_object() {
    assert!(business_ok(&json!({ "ret": 0 })));
    assert!(!business_ok(&json!({ "ret": 1 })));
    assert!(!business_ok(&json!({ "errcode": "x" })));
    assert!(!business_ok(&json!([])));
    assert!(!business_ok(&json!(null)));
}

#[test]
fn validates_ids_and_base() {
    assert!(safe_id("abc_1-x"));
    assert!(!safe_id("../x") && !safe_id("") && !safe_id("a.b"));
    assert!(base_ok(BASE) && base_ok("https://ilinkai.weixin.qq.com/"));
    assert!(
        !base_ok("http://ilinkai.weixin.qq.com") && !base_ok("https://ilinkai.weixin.qq.com.evil")
    );
}

#[test]
fn media_must_be_a_single_direct_item_from_the_owner() {
    let mut m = msg(22, "");
    m["item_list"] = json!([{"type":3,"voice_item":{"text":"check tests"}}]);
    let parsed = parse_inbound(&m, OWNER, BOT).unwrap();
    assert!(parsed.text.is_empty());
    assert_eq!(
        parsed.incoming,
        Some(Incoming::Voice(Some("check tests".into())))
    );
    assert!(parse_inbound(&m, "someone", BOT).is_none());
    assert!(parse_inbound(&m, OWNER, "someone").is_none());
    for (key, val) in [("group_id", json!(1)), ("quote", json!(true))] {
        let mut other = m.clone();
        other[key] = val;
        assert!(parse_inbound(&other, OWNER, BOT).is_none());
    }
    let mut quoted = m.clone();
    quoted["item_list"][0]["voice_item"]["ref_msg"] = json!({"id":1});
    assert!(parse_inbound(&quoted, OWNER, BOT).is_none());
    m["item_list"][0]["text_item"] = json!({"text":"switch"});
    assert!(parse_inbound(&m, OWNER, BOT).is_none());
}
