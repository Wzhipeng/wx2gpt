//! Command approvals from the phone, against a fake app-server: what the
//! phone sees, what it may answer, and the exact JSON-RPC answer Codex
//! gets back.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::fakes::{Rig, INTERNAL_DEFAULT};
use crate::codex::{Connection, Events};
use crate::gateway::approvals::Held;
use crate::gateway::ManagedSession;

struct Server {
    session: ManagedSession,
    from_client: BufReader<UnixStream>,
    to_client: UnixStream,
}

impl Server {
    fn new() -> Server {
        let (connection, from_client, to_client) =
            Connection::fake(Events::ForwardHoldingApprovals);
        Server {
            session: ManagedSession {
                connection,
                thread_id: "th_1".into(),
            },
            from_client: BufReader::new(from_client),
            to_client,
        }
    }

    /// Codex asks to approve `command`; returns the forwarded params.
    fn asks(&mut self, id: u64, command: &str, decisions: Value) -> Value {
        let msg = json!({
            "id": id,
            "method": "item/commandExecution/requestApproval",
            "params": {
                "threadId": "th_1", "turnId": "tu_1", "itemId": "call_1",
                "approvalId": "ap_1", "kind": "command", "environmentId": "local",
                "command": command, "cwd": "/",
                "availableDecisions": decisions,
                "proposedExecpolicyAmendment": ["ls"]
            }
        });
        self.to_client
            .write_all(format!("{msg}\n").as_bytes())
            .unwrap();
        let ev = self
            .session
            .connection
            .next_event(Duration::from_secs(5))
            .expect("forwarded");
        ev["params"].clone()
    }

    /// Codex settles request `id` itself; returns the forwarded event.
    fn resolves(&mut self, id: u64) -> Value {
        let msg = json!({ "method": "serverRequest/resolved",
            "params": { "threadId": "th_1", "requestId": id } });
        self.to_client
            .write_all(format!("{msg}\n").as_bytes())
            .unwrap();
        self.session
            .connection
            .next_event(Duration::from_secs(5))
            .expect("forwarded")
    }

    /// The next answer Codex received.
    fn answer(&mut self) -> Value {
        let mut line = String::new();
        self.from_client.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
}

fn ask<'a>(rig: &'a Rig, server: &Server, params: &Value, held: &mut Option<Held<'a>>) {
    let slot = rig.gateway.slot(INTERNAL_DEFAULT).unwrap();
    rig.gateway.ask_approval(
        &slot,
        &server.session,
        "tu_1",
        params,
        "默认聊天",
        "ctx",
        held,
    );
}

fn settle(rig: &Rig, held: &mut Option<Held<'_>>) {
    let slot = rig.gateway.slot(INTERNAL_DEFAULT).unwrap();
    rig.gateway.settle_approval(&slot, held);
}

/// The code in the last prompt: the six characters after "同意 ".
fn code_in(prompt: &str) -> String {
    let at = prompt.find("同意 ").expect("code") + "同意 ".len();
    prompt[at..].chars().take(6).collect()
}

#[test]
fn a_one_time_accept_or_a_refusal_answers_the_exact_request() {
    let rig = Rig::with_phone_approvals();
    let mut server = Server::new();
    let mut held = None;
    // Shown whole and unmasked, with a one-time code.
    let params = server.asks(7, "/bin/zsh -c 'ls -la'", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    assert!(held.is_some());
    let prompt = rig.last();
    assert!(prompt.contains("\n/bin/zsh -c 'ls -la'\n"), "{prompt}");
    assert!(prompt.contains("不显示路径"), "{prompt}");
    let code = code_in(&prompt);
    // A bare word or a wrong code answers nothing and is not forwarded.
    rig.send("同意");
    assert!(rig.last().contains("同意 代码"), "{}", rig.last());
    rig.send("同意 ZZZZZZ");
    assert!(rig.last().contains("代码不对"), "{}", rig.last());
    settle(&rig, &mut held);
    assert!(held.is_some());
    assert!(rig.codex.jobs().is_empty());
    // The right code, in a later message: accept once.
    rig.send(&format!("同意 {}", code.to_lowercase()));
    settle(&rig, &mut held);
    assert!(held.is_none());
    assert_eq!(
        server.answer(),
        json!({ "id": 7, "result": { "decision": "accept" } })
    );
    assert!(rig.last().contains("只运行这一次"), "{}", rig.last());
    // The code is used up.
    rig.send(&format!("同意 {code}"));
    assert!(rig.last().contains("没有等待中的审批"), "{}", rig.last());

    // Deny.
    let params = server.asks(8, "make test", json!(["accept", "decline"]));
    ask(&rig, &server, &params, &mut held);
    let code = code_in(&rig.last());
    rig.send(&format!("拒绝 {code}"));
    settle(&rig, &mut held);
    assert_eq!(
        server.answer(),
        json!({ "id": 8, "result": { "decision": "decline" } })
    );
    assert!(rig.last().contains("已拒绝"), "{}", rig.last());
    assert!(rig.codex.jobs().is_empty());
}

#[test]
fn anything_unclear_or_interrupted_is_declined() {
    let rig = Rig::with_phone_approvals();
    let mut server = Server::new();
    let mut held = None;
    // Lasting permission only: declined without asking.
    let params = server.asks(1, "ls", json!(["acceptForSession", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    assert!(held.is_none());
    assert_eq!(server.answer()["result"], json!({ "decision": "cancel" }));
    assert!(rig.last().contains("长期授权"), "{}", rig.last());
    // Another folder or more permissions: declined without asking.
    let mut params = server.asks(10, "ls", json!(["accept", "cancel"]));
    params["networkApprovalContext"] = json!({ "host": "example.invalid" });
    ask(&rig, &server, &params, &mut held);
    assert!(held.is_none());
    assert_eq!(server.answer()["id"], 10);
    assert!(rig.last().contains("网络或其他权限"), "{}", rig.last());
    let mut params = server.asks(11, "ls", json!(["accept", "cancel"]));
    params["cwd"] = json!("/elsewhere");
    ask(&rig, &server, &params, &mut held);
    assert_eq!(server.answer()["id"], 11);
    assert!(rig.last().contains("工作目录"), "{}", rig.last());
    // A credential-looking command never reaches the phone.
    let params = server.asks(
        2,
        "export API_TOKEN=generic-example-text",
        json!(["accept", "cancel"]),
    );
    ask(&rig, &server, &params, &mut held);
    assert_eq!(server.answer()["id"], 2);
    assert!(!rig.last().contains("generic-example-text"));
    // A second request while one waits.
    let params = server.asks(3, "ls", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    let params = server.asks(4, "pwd", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    assert_eq!(
        server.answer(),
        json!({ "id": 4, "result": { "decision": "cancel" } })
    );
    // Three wrong codes refuse it.
    for _ in 0..3 {
        rig.send("同意 ZZZZZZ");
    }
    settle(&rig, &mut held);
    assert_eq!(
        server.answer(),
        json!({ "id": 3, "result": { "decision": "cancel" } })
    );
    // The turn ends with one waiting: declined when dropped.
    let params = server.asks(5, "ls", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    drop(held.take());
    assert_eq!(
        server.answer(),
        json!({ "id": 5, "result": { "decision": "cancel" } })
    );
    assert!(rig.last().contains("审批已取消"), "{}", rig.last());
    // Codex settles the waiting request itself: over at once.
    let params = server.asks(9, "ls", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    let ev = server.resolves(9);
    rig.gateway.approval_resolved(&ev["params"], &mut held);
    assert!(held.is_none());
    assert!(rig.last().contains("已由 Codex 结束"), "{}", rig.last());
    assert!(
        server
            .session
            .connection
            .answer(&json!(9), json!({}))
            .is_err(),
        "answered once at most"
    );
    // Saved access changes while one waits.
    let params = server.asks(6, "ls", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    let code = code_in(&rig.last());
    rig.access.change_saved();
    rig.send(&format!("同意 {code}"));
    settle(&rig, &mut held);
    assert!(held.is_none());
    assert_eq!(
        server.answer(),
        json!({ "id": 6, "result": { "decision": "cancel" } })
    );
}

#[test]
fn a_prompt_wechat_did_not_confirm_is_declined_and_bare_words_stay_text() {
    let rig = Rig::with_phone_approvals();
    let mut server = Server::new();
    let mut held = None;
    rig.deliveries(crate::wechat::Delivery::Uncertain);
    let params = server.asks(1, "ls", json!(["accept", "cancel"]));
    ask(&rig, &server, &params, &mut held);
    assert!(held.is_none());
    assert_eq!(server.answer()["result"], json!({ "decision": "cancel" }));
    rig.deliveries(crate::wechat::Delivery::Confirmed);
    // With nothing waiting, the bare word is ordinary text for the chat.
    rig.send("同意");
    let end = Instant::now() + Duration::from_secs(5);
    while rig.codex.jobs().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.codex.jobs()[0].1, "同意");
}

#[test]
fn code_forms_never_reach_a_chat_even_with_approvals_off() {
    // No approvals here, and 支付 selected: a late or mistyped answer
    // must not become a message to it.
    let rig = Rig::new();
    rig.send("切换");
    let n = rig.number_of("支付");
    rig.send(&n);
    for text in [
        "同意 K7Q2MX",
        "拒绝 K7Q2M",
        "approve K7Q2MX now",
        "deny ABCDEF",
    ] {
        rig.send(text);
        assert!(rig.last().contains("没有"), "{text}: {}", rig.last());
    }
    std::thread::sleep(Duration::from_millis(50));
    assert!(rig.codex.jobs().is_empty(), "{:?}", rig.codex.jobs());
    // Ordinary sentences still go through.
    rig.send("approve the plan please");
    let end = Instant::now() + Duration::from_secs(5);
    while rig.codex.jobs().is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.codex.jobs()[0].1, "approve the plan please");
}
