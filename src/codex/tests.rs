use super::inventory::index_entry_matches;
use serde_json::{json, Value};

use super::*;

const CID: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn turn(status: &str, client: &str, finals: &[&str]) -> Value {
    let mut items = vec![json!({ "type": "userMessage", "clientId": client, "content": [] })];
    items.push(json!({ "type": "agentMessage", "phase": "commentary", "text": "working" }));
    for f in finals {
        items.push(json!({ "type": "agentMessage", "phase": "final_answer", "text": f }));
    }
    json!({ "id": "t", "status": status, "items": items })
}

fn list(turns: Vec<Value>) -> Value {
    json!({ "data": turns })
}

#[test]
fn correlation_rules() {
    let other = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
    assert_eq!(
        correlate(
            &list(vec![
                turn("completed", other, &["x"]),
                turn("completed", CID, &["ok"])
            ]),
            CID
        ),
        Correlation::Completed("ok".into())
    );
    assert_eq!(
        correlate(&list(vec![turn("completed", other, &["x"])]), CID),
        Correlation::Pending
    );
    assert_eq!(
        correlate(&list(vec![turn("interrupted", CID, &[])]), CID),
        Correlation::Pending
    );
    assert_eq!(
        correlate(&list(vec![turn("inProgress", CID, &[])]), CID),
        Correlation::Pending
    );
    assert_eq!(
        correlate(&list(vec![turn("failed", CID, &[])]), CID),
        Correlation::Failed
    );
    assert_eq!(
        correlate(&list(vec![turn("completed", CID, &["a", "b"])]), CID),
        Correlation::Ambiguous
    );
    assert_eq!(
        correlate(&list(vec![turn("completed", CID, &[])]), CID),
        Correlation::Ambiguous
    );
    assert_eq!(
        correlate(
            &list(vec![
                turn("completed", CID, &["a"]),
                turn("completed", CID, &["a"])
            ]),
            CID
        ),
        Correlation::Ambiguous
    );
    let mut mixed = turn("completed", CID, &["a"]);
    mixed["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "type": "userMessage", "clientId": other }));
    assert_eq!(correlate(&list(vec![mixed]), CID), Correlation::Ambiguous);
    assert_eq!(correlate(&json!({}), CID), Correlation::Pending);
}

#[test]
fn thread_verification() {
    let read = json!({ "thread": { "id": CID, "cwd": "/w" } });
    assert!(verify_existing(&read, CID, "/w"));
    assert!(!verify_existing(
        &json!({"thread":{"id":CID,"cwd":"/w","archived":"false"}}),
        CID,
        "/w"
    ));
    assert!(!verify_existing(&read, CID, "/x"));
    for child in [
        json!({ "thread": { "id": CID, "cwd": "/w", "parentThreadId": "p" } }),
        json!({ "thread": { "id": CID, "cwd": "/w", "ephemeral": true } }),
        json!({ "thread": { "id": CID, "cwd": "/w", "canAcceptDirectInput": false } }),
        json!({ "thread": { "id": CID, "cwd": "/w", "environments": [{}] } }),
        json!({ "thread": { "id": CID, "cwd": "/w", "source": { "subAgent": {} } } }),
    ] {
        assert!(!verify_existing(&child, CID, "/w"), "{child}");
    }
    assert!(!verify_existing(
        &json!({ "thread": { "id": "not-a-uuid", "cwd": "/w" } }),
        "not-a-uuid",
        "/w"
    ));
    assert!(!index_entry_matches(
        &json!({ "id": CID, "cwd": "/w", "attachedToThreadId": "p" }),
        CID,
        "/w"
    ));
    assert!(!verify_existing(
        &json!({ "thread": { "id": CID, "cwd": "/w", "archived": true } }),
        CID,
        "/w"
    ));
    assert!(index_entry_matches(
        &json!({ "id": CID, "cwd": "/w" }),
        CID,
        "/w"
    ));
    assert!(!index_entry_matches(
        &json!({ "id": CID, "cwd": "/x" }),
        CID,
        "/w"
    ));
    assert!(!index_entry_matches(&json!({ "id": CID }), CID, "/w"));
    assert!(!index_entry_matches(
        &json!({ "id": CID, "cwd": "/w", "archived": true }),
        CID,
        "/w"
    ));

    let p = managed_start_params("/w");
    for k in ["environments", "baseInstructions", "developerInstructions"] {
        assert!(p.get(k).is_some());
    }
    let good = json!({
        "isolatedDynamicTools": true,
        "thread": { "id": "th_1", "cwd": "/w", "ephemeral": true, "environments": [] },
        "sandbox": { "type": "readOnly" },
        "approvalPolicy": "never"
    });
    assert_eq!(verify_started(&good, "/w").as_deref(), Some("th_1"));
    for (ptr, val) in [
        ("/isolatedDynamicTools", json!(false)),
        ("/thread/environments", json!([{"id": "unexpected"}])),
        ("/thread/environments", Value::Null),
        ("/thread/ephemeral", json!(false)),
        ("/thread/cwd", json!("/x")),
        ("/sandbox/type", json!("workspaceWrite")),
        ("/approvalPolicy", json!("onRequest")),
        ("/thread/id", json!("../x")),
    ] {
        let mut r = good.clone();
        *r.pointer_mut(ptr).unwrap() = val;
        assert_eq!(verify_started(&r, "/w"), None, "{ptr}");
    }
    let mut unsupported = good;
    unsupported
        .as_object_mut()
        .unwrap()
        .remove("isolatedDynamicTools");
    assert_eq!(verify_started(&unsupported, "/w"), None);
}

fn item_ev(thread: &str, turn: &str, phase: &str, text: &str) -> Value {
    json!({ "method": "item/completed", "params": { "threadId": thread, "turnId": turn,
        "item": { "type": "agentMessage", "phase": phase, "text": text } } })
}

fn done_ev(thread: &str, turn: &str, status: &str) -> Value {
    json!({ "method": "turn/completed", "params": { "threadId": thread, "turn": { "id": turn, "status": status } } })
}

#[test]
fn managed_turn_tracking() {
    let mut t = TurnTracker::new("th", "tu");
    t.observe(&item_ev("th", "old", "final_answer", "stale"));
    t.observe(&item_ev("other", "tu", "final_answer", "wrong thread"));
    t.observe(&item_ev("th", "tu", "commentary", "thinking"));
    t.observe(&done_ev("th", "old", "completed"));
    assert_eq!(t.outcome(), None);
    t.observe(&item_ev("th", "tu", "final_answer", "answer"));
    t.observe(&done_ev("th", "tu", "completed"));
    assert_eq!(t.outcome(), Some(TurnEnd::Completed(Some("answer".into()))));

    let mut t = TurnTracker::new("th", "tu");
    t.observe(&item_ev("th", "tu", "final_answer", "a"));
    t.observe(&item_ev("th", "tu", "final_answer", "b"));
    t.observe(&done_ev("th", "tu", "completed"));
    assert_eq!(t.outcome(), Some(TurnEnd::Ambiguous));

    let mut t = TurnTracker::new("th", "tu");
    t.observe(&done_ev("th", "tu", "interrupted"));
    assert_eq!(t.outcome(), Some(TurnEnd::Interrupted));
    let mut t = TurnTracker::new("th", "tu");
    t.observe(&done_ev("th", "tu", "failed"));
    assert_eq!(t.outcome(), Some(TurnEnd::Failed));
}

#[test]
fn queue_and_turn_evidence_is_ours_only() {
    use serde_json::json;
    let list = json!({ "data": [
        { "id": "t2", "status": "inProgress", "startedAt": 1_700_000_100u64, "completedAt": null,
          "items": [{ "type": "userMessage", "clientId": "other" }] },
        { "id": "t1", "status": "completed", "startedAt": 1_700_000_000u64, "completedAt": 1_700_000_050u64,
          "items": [{ "type": "userMessage", "clientId": "mine" }] }
    ]});
    assert!(
        !super::ours_in_progress(&list, "mine"),
        "another turn running is not ours"
    );
    assert!(super::ours_in_progress(&list, "other"));
    let times = super::turn_times(&list).unwrap();
    assert_eq!(times[0].started, Some(1_700_000_100));
    assert_eq!(times[0].completed, None);
    assert!(times[0].in_progress);
    assert_eq!(times[1].completed, Some(1_700_000_050));
    assert!(super::turn_times(&json!({})).is_none());
    let queue = json!({ "data": [{ "id": "q1", "clientUserMessageId": "mine", "input": [] }], "nextCursor": null });
    assert_eq!(super::queued(&queue, "mine"), Some(true));
    assert_eq!(super::queued(&queue, "other"), Some(false));
    assert_eq!(super::queued(&json!({ "error": 1 }), "mine"), None);
}
