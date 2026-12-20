use super::verification::final_answer;
use super::*;

const A: &str = "11111111-1111-4111-8111-111111111111";
const OP: &str = "22222222-2222-4222-8222-222222222222";
const NEW: &str = "33333333-3333-4333-8333-333333333333";
const OLD: &str = "44444444-4444-4444-8444-444444444444";
const NONCE: &str = "0a1b2c3d";

fn thread(id: &str, name: &str, preview: &str) -> Value {
    json!({ "thread": { "id": id, "cwd": FIXTURE_CWD, "name": name, "preview": preview } })
}

fn turn(id: &str, status: &str, text: &str) -> Value {
    json!({ "id": id, "status": status, "items": [
        { "type": "userMessage", "content": [] },
        { "type": "agentMessage", "phase": "commentary", "text": "thinking" },
        { "type": "agentMessage", "phase": "final_answer", "text": text }
    ]})
}

#[test]
fn uuid_rules() {
    assert!(canonical_uuid(A));
    assert!(!canonical_uuid("11111111-1111-4111-8111-11111111111A"));
    assert!(!canonical_uuid("111111111111-4111-8111-111111111111-"));
    assert!(!canonical_uuid(""));
    let v4 = uuid_v4().unwrap();
    assert!(canonical_uuid(&v4));
    assert_eq!(&v4[14..15], "4");
    assert!(matches!(&v4[19..20], "8" | "9" | "a" | "b"));
    assert_ne!(uuid_v4().unwrap(), v4);
}

#[test]
fn fixture_guards() {
    assert!(fixture_ok(
        &thread(A, NAME_A, "x WX-SEED-A y"),
        A,
        NAME_A,
        SEED_A
    ));
    assert!(!fixture_ok(
        &thread(OP, NAME_A, "WX-SEED-A"),
        A,
        NAME_A,
        SEED_A
    ));
    assert!(!fixture_ok(
        &thread(A, NAME_B, "WX-SEED-A"),
        A,
        NAME_A,
        SEED_A
    ));
    assert!(!fixture_ok(
        &thread(A, NAME_A, "WX-SEED-B"),
        A,
        NAME_A,
        SEED_A
    ));
    let mut wrong_cwd = thread(A, NAME_A, "WX-SEED-A");
    wrong_cwd["thread"]["cwd"] = json!("/tmp");
    assert!(!fixture_ok(&wrong_cwd, A, NAME_A, SEED_A));
    assert!(queue_empty(&json!({ "data": [] })));
    assert!(!queue_empty(&json!({ "data": [{}] })));
    assert!(!queue_empty(&json!({})));
    assert_eq!(
        latest_completed(&json!({ "data": [turn(A, "completed", "")] })),
        Some(A)
    );
    assert_eq!(
        latest_completed(&json!({ "data": [turn(A, "inProgress", "")] })),
        None
    );
    assert_eq!(latest_completed(&json!({ "data": [] })), None);
}

#[test]
fn reply_validation() {
    let ok = marker('A', CODE_A, NONCE);
    assert_eq!(ok, "WX-A-LIME-0a1b2c3d");
    let known = HashSet::from([OLD.to_owned()]);
    let list =
        |text: &str| json!({ "data": [turn(NEW, "completed", text), turn(OLD, "completed", "")] });
    assert!(new_turn_verified(&list(&ok), OLD, &known, &ok));
    for bad in [
        "WX-A-PLUM-0a1b2c3d",
        "WX-A-LIME-ffffffff",
        "WX-A-LIME-0a1b2c3d.",
        " WX-A-LIME-0a1b2c3d",
        "WX-A-CODE-0a1b2c3d",
        "",
    ] {
        assert!(!new_turn_verified(&list(bad), OLD, &known, &ok), "{bad}");
    }
    let mut two = turn(NEW, "completed", &ok);
    two["items"].as_array_mut().unwrap().push(json!({
        "type": "agentMessage", "phase": "final_answer", "text": ok
    }));
    assert_eq!(final_answer(&two), None);
    assert_eq!(final_answer(&turn(NEW, "interrupted", &ok)), None);
    let mut commentary = turn(NEW, "completed", "x");
    commentary["items"][1]["text"] = json!(ok);
    assert_eq!(final_answer(&commentary), Some("x"));
}

#[test]
fn turn_identity() {
    let ok = marker('B', CODE_B, NONCE);
    let known = HashSet::from([OP.to_owned(), OLD.to_owned()]);
    // Operator turn may look interrupted while still running in the GUI.
    let list = |newer: Value| json!({ "data": [newer, turn(OP, "interrupted", &ok), turn(OLD, "completed", &ok)] });
    assert!(new_turn_verified(
        &list(turn(NEW, "completed", &ok)),
        OP,
        &known,
        &ok
    ));
    assert!(!new_turn_verified(
        &list(turn(NEW, "inProgress", &ok)),
        OP,
        &known,
        &ok
    ));
    assert!(!new_turn_verified(
        &list(turn(NEW, "interrupted", &ok)),
        OP,
        &known,
        &ok
    ));
    // A turn already present at preflight is not ours.
    assert!(!new_turn_verified(
        &list(turn(OLD, "completed", &ok)),
        OP,
        &known,
        &ok
    ));
    // The anchor itself never counts, even with matching text.
    assert!(!new_turn_verified(
        &json!({ "data": [turn(OP, "completed", &ok)] }),
        OP,
        &known,
        &ok
    ));
    // Without the anchor in view, ordering is unknown.
    assert!(!new_turn_verified(
        &json!({ "data": [turn(NEW, "completed", &ok)] }),
        OP,
        &known,
        &ok
    ));
    // Turns older than the anchor are ignored.
    let older = json!({ "data": [turn(OP, "inProgress", ""), turn(NEW, "completed", &ok)] });
    assert!(!new_turn_verified(&older, OP, &HashSet::new(), &ok));
    // The other thread's marker is rejected.
    let a_marker = marker('A', CODE_A, NONCE);
    assert!(!new_turn_verified(
        &list(turn(NEW, "completed", &a_marker)),
        OP,
        &known,
        &ok
    ));
}

#[test]
fn steer_and_reply() {
    assert_eq!(
        classify_steer(Ok(json!({ "turnId": OP })), OP),
        Steer::Accepted
    );
    assert_eq!(
        classify_steer(Ok(json!({ "turnId": NEW })), OP),
        Steer::Unknown
    );
    assert_eq!(classify_steer(Err(CallError::Rpc), OP), Steer::Rejected);
    assert_eq!(classify_steer(Err(CallError::Timeout), OP), Steer::Unknown);
    assert_eq!(
        reply_text(
            "abcd1234",
            Some("WX-A-LIME-n"),
            Some("WX-B-PLUM-n"),
            Steer::Rejected,
            None
        ),
        "wx-codex-abcd1234 WX-A-LIME-n WX-B-PLUM-n B_STEER_REJECTED"
    );
    assert_eq!(
        reply_text("abcd1234", None, None, Steer::NotSent, Some("PREFLIGHT")),
        "wx-codex-abcd1234 A-unverified B-unverified B_STEER_NOT_SENT ABORTED_PREFLIGHT"
    );
}
