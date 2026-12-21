use serde_json::json;

use super::*;

const ROOT: &str = "/work/shop";

fn turn(items: Value) -> Value {
    json!({ "id": "turn_1", "status": "completed", "items": items })
}

fn file_change(status: &str, changes: Value) -> Value {
    json!({ "type": "fileChange", "id": "fc", "status": status, "changes": changes })
}

#[test]
fn add_delete_update_and_move_become_one_applicable_patch() {
    let t = turn(json!([
        { "type": "userMessage", "clientId": "c1" },
        file_change("completed", json!([
            { "path": "/work/shop/new.txt", "kind": { "type": "add" }, "diff": "hello\n你好" },
            { "path": "/work/shop/old.txt", "kind": { "type": "delete" }, "diff": "delete\n" },
            { "path": "/work/shop/src/a.rs", "kind": { "type": "update", "move_path": null },
              "diff": "@@ -1 +1 @@\n-before\n+after\n" },
            { "path": "src/b.rs", "kind": { "type": "update", "movePath": "/work/shop/src/c.rs" },
              "diff": "--- /work/shop/src/b.rs\n+++ /work/shop/src/c.rs\n@@ -1,2 +1,2 @@\n x\n-y\n+z\n" }
        ])),
        { "type": "agentMessage", "phase": "final_answer", "text": "done" }
    ]));
    let p = patch_for_turn(&t, ROOT).unwrap();
    assert!(!p.partial);
    let expected = "\
diff --git a/new.txt b/new.txt
new file mode 100644
--- /dev/null
+++ b/new.txt
@@ -0,0 +1,2 @@
+hello
+你好
\\ No newline at end of file
diff --git a/old.txt b/old.txt
deleted file mode 100644
--- a/old.txt
+++ /dev/null
@@ -1 +0,0 @@
-delete
diff --git a/src/a.rs b/src/a.rs
--- a/src/a.rs
+++ b/src/a.rs
@@ -1 +1 @@
-before
+after
diff --git a/src/b.rs b/src/c.rs
rename from src/b.rs
rename to src/c.rs
--- a/src/b.rs
+++ b/src/c.rs
@@ -1,2 +1,2 @@
 x
-y
+z
";
    assert_eq!(p.text, expected);
    let stats: Vec<(&str, usize, usize)> = p
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.added, f.removed))
        .collect();
    assert_eq!(
        stats,
        [
            ("new.txt", 2, 0),
            ("old.txt", 0, 1),
            ("src/a.rs", 1, 1),
            ("src/b.rs", 1, 1)
        ]
    );
    assert_eq!(
        p.files[3].kind,
        Kind::Move {
            to: "src/c.rs".into()
        }
    );
    assert_eq!(p.files[0].kind, Kind::Add);
}

#[test]
fn empty_partial_outside_and_malformed_reports_are_told_apart() {
    // No file changes at all (for example only shell edits).
    let none = turn(json!([{ "type": "commandExecution", "status": "completed" }]));
    assert_eq!(patch_for_turn(&none, ROOT), Err(Refusal::Empty));
    // A failed change next to a completed one: partial, and said so.
    let mixed = turn(json!([
        file_change("failed", json!([])),
        file_change(
            "completed",
            json!([
                { "path": "a.txt", "kind": "add", "diff": "x\n" }
            ])
        )
    ]));
    assert!(patch_for_turn(&mixed, ROOT).unwrap().partial);
    // Only declined or running changes: nothing to send.
    let declined = turn(json!([file_change("declined", json!([]))]));
    assert_eq!(patch_for_turn(&declined, ROOT), Err(Refusal::Empty));
    // Paths outside the project refuse the whole patch.
    for path in [
        "/etc/passwd",
        "/work/shopping/x",
        "../x",
        "a/../../x",
        "a\nb",
        "/work/shop",
    ] {
        let t = turn(json!([file_change(
            "completed",
            json!([
                { "path": path, "kind": "add", "diff": "x\n" }
            ])
        )]));
        assert_eq!(
            patch_for_turn(&t, ROOT),
            Err(Refusal::OutsideProject),
            "{path}"
        );
    }
    let escape = turn(json!([file_change(
        "completed",
        json!([
            { "path": "a", "kind": { "type": "update", "move_path": "/tmp/a" }, "diff": "" }
        ])
    )]));
    assert_eq!(patch_for_turn(&escape, ROOT), Err(Refusal::OutsideProject));
    // Unknown kinds or an update that is not a hunk.
    for change in [
        json!({ "path": "a", "kind": "chmod", "diff": "" }),
        json!({ "path": "a", "kind": "update", "diff": "just text\n" }),
        json!({ "path": "a", "kind": "add" }),
    ] {
        let t = turn(json!([file_change("completed", json!([change]))]));
        assert_eq!(patch_for_turn(&t, ROOT), Err(Refusal::Unreadable));
    }
}

#[test]
fn oversized_patches_are_refused_not_cut() {
    let big = "x\n".repeat(MAX_PATCH_BYTES / 2 + 1);
    let t = turn(json!([file_change(
        "completed",
        json!([
            { "path": "big.txt", "kind": "add", "diff": big }
        ])
    )]));
    assert_eq!(patch_for_turn(&t, ROOT), Err(Refusal::TooLarge));
}

#[test]
fn only_the_single_completed_turn_of_our_message_counts() {
    let list = json!({ "data": [
        { "id": "t2", "status": "completed", "items": [{ "type": "userMessage", "clientId": "other" }] },
        { "id": "t1", "status": "completed", "items": [{ "type": "userMessage", "clientId": "c1" }] }
    ]});
    assert_eq!(turn_with_client_id(&list, "c1").unwrap()["id"], "t1");
    assert!(turn_with_client_id(&list, "missing").is_none());
    let twice = json!({ "data": [
        { "status": "completed", "items": [{ "type": "userMessage", "clientId": "c1" }] },
        { "status": "completed", "items": [{ "type": "userMessage", "clientId": "c1" }] }
    ]});
    assert!(turn_with_client_id(&twice, "c1").is_none());
    let running = json!({ "data": [
        { "status": "inProgress", "items": [{ "type": "userMessage", "clientId": "c1" }] }
    ]});
    assert!(turn_with_client_id(&running, "c1").is_none());
    let merged = json!({ "data": [
        { "status": "completed", "items": [
            { "type": "userMessage", "clientId": "c1" },
            { "type": "userMessage", "clientId": "c2" }
        ] }
    ]});
    assert!(turn_with_client_id(&merged, "c1").is_none());
}

#[test]
fn git_headers_on_a_move_and_credential_files_are_handled() {
    // A move whose body carries git headers, and a pure rename.
    let t = turn(json!([file_change(
        "completed",
        json!([
            { "path": "/work/shop/a.rs", "kind": { "type": "update", "move_path": "/work/shop/b.rs" },
              "diff": "diff --git a/a.rs b/b.rs\nsimilarity index 90%\nrename from a.rs\nrename to b.rs\n--- a/a.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-x\n+y\n" },
            { "path": "c.rs", "kind": { "type": "update", "move_path": "d.rs" },
              "diff": "rename from c.rs\nrename to d.rs\n" }
        ])
    )]));
    let p = patch_for_turn(&t, ROOT).unwrap();
    assert_eq!(
        p.text,
        "diff --git a/a.rs b/b.rs\nrename from a.rs\nrename to b.rs\n--- a/a.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-x\n+y\ndiff --git a/c.rs b/d.rs\nrename from c.rs\nrename to d.rs\n"
    );
    for path in [
        ".env",
        "app/.env.local",
        "keys/id_ed25519",
        "certs/server.pem",
        "deploy.key",
    ] {
        let t = turn(json!([file_change(
            "completed",
            json!([
                { "path": path, "kind": "add", "diff": "x\n" }
            ])
        )]));
        assert_eq!(
            patch_for_turn(&t, ROOT),
            Err(Refusal::SensitiveFile),
            "{path}"
        );
    }
    let moved = turn(json!([file_change(
        "completed",
        json!([
            { "path": "notes.txt", "kind": { "type": "update", "move_path": ".env" }, "diff": "" }
        ])
    )]));
    assert_eq!(patch_for_turn(&moved, ROOT), Err(Refusal::SensitiveFile));
    // A single body over the limit is refused before it is copied.
    let big = turn(json!([file_change(
        "completed",
        json!([
            { "path": "big.txt", "kind": "add", "diff": "y".repeat(MAX_PATCH_BYTES + 1) }
        ])
    )]));
    assert_eq!(patch_for_turn(&big, ROOT), Err(Refusal::TooLarge));
}

#[test]
fn a_real_move_drops_only_its_exact_moved_to_trailer() {
    let t = turn(json!([file_change(
        "completed",
        json!([
            { "path": "/work/shop/billing.txt",
              "kind": { "type": "update", "move_path": "/work/shop/moved.txt" },
              "diff": "@@ -1 +1 @@\n-before\n+after\n\n\nMoved to: /work/shop/moved.txt" }
        ])
    )]));
    let p = patch_for_turn(&t, ROOT).unwrap();
    assert_eq!(
        p.text,
        "diff --git a/billing.txt b/moved.txt\nrename from billing.txt\nrename to moved.txt\n--- a/billing.txt\n+++ b/moved.txt\n@@ -1 +1 @@\n-before\n+after\n"
    );
    assert!(!p.text.contains("/work/shop"));
    // A trailer naming another destination is not removed, so it is refused.
    let other = turn(json!([file_change(
        "completed",
        json!([
            { "path": "/work/shop/billing.txt",
              "kind": { "type": "update", "move_path": "/work/shop/moved.txt" },
              "diff": "@@ -1 +1 @@\n-before\n+after\n\n\nMoved to: /work/shop/elsewhere.txt" }
        ])
    )]));
    assert_eq!(patch_for_turn(&other, ROOT), Err(Refusal::Unreadable));
    // A pure move whose body is only the trailer.
    let pure = turn(json!([file_change(
        "completed",
        json!([
            { "path": "/work/shop/a.txt",
              "kind": { "type": "update", "move_path": "/work/shop/b.txt" },
              "diff": "Moved to: /work/shop/b.txt" }
        ])
    )]));
    assert_eq!(
        patch_for_turn(&pure, ROOT).unwrap().text,
        "diff --git a/a.txt b/b.txt\nrename from a.txt\nrename to b.txt\n"
    );
}
