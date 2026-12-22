use super::*;
use crate::platform::private_fs::testdir::TempDir;
use crate::wechat::Delivery;
use std::collections::HashMap;
use std::sync::mpsc;

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl Secrets for MemSecrets {
    fn set(&self, a: &str, s: &str) -> Result<(), &'static str> {
        lock(&self.0).insert(a.into(), s.into());
        Ok(())
    }
    fn get(&self, a: &str) -> Result<String, &'static str> {
        lock(&self.0).get(a).cloned().ok_or("missing")
    }
    fn delete(&self, a: &str) -> Result<(), &'static str> {
        lock(&self.0).remove(a);
        Ok(())
    }
}

#[derive(Default)]
struct Recorder(Mutex<Vec<(String, String)>>);

impl Sink for Recorder {
    fn deliver(&self, context: &str, text: &str) -> Delivery {
        lock(&self.0).push((context.into(), text.into()));
        Delivery::Confirmed
    }
}

const URL: &str = "https://hooks.openai.com/mcp/events?token=private";

fn secret() -> String {
    use base64::Engine;
    format!(
        "whsec_{}",
        base64::engine::general_purpose::STANDARD.encode([9u8; 32])
    )
}

fn params(code: Option<&str>) -> Value {
    let mut args = json!({});
    if let Some(c) = code {
        args["activation_code"] = json!(c);
    }
    json!({ "name": EVENT_NAME, "arguments": args,
        "delivery": { "mode": "webhook", "url": URL, "secret": secret() }, "cursor": null })
}

fn unsub_params(url: &str) -> Value {
    json!({ "name": EVENT_NAME, "arguments": {},
        "delivery": { "mode": "webhook", "url": url } })
}

/// Offline receiver: echoes challenges, accepts events, counts calls.
fn echo() -> (Box<Transport>, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let post: Box<Transport> = Box::new(move |_, _, _, _, _, body| {
        let v: Value = serde_json::from_slice(body).unwrap();
        lock(&log).push(v.clone());
        Ok(match v.get("challenge") {
            Some(c) => serde_json::to_vec(&json!({ "challenge": c })).unwrap(),
            None => Vec::new(),
        })
    });
    (post, seen)
}

fn offline() -> Box<Transport> {
    Box::new(|_, _, _, _, _, _| Err(SendError::Refused("offline")))
}

fn service(dir: &Path, secrets: Arc<MemSecrets>) -> Arc<Service> {
    Service::open_with(dir, "owner-a", secrets, offline()).unwrap()
}

fn activate() {
    set_activation(&activation_digest("ABC123"), platform::now_ms() + 60_000);
}

impl Service {
    fn inject(&self, id: &str, text: &str, context: &str, accepted: bool) {
        let mut inner = lock(&self.inner);
        let generation = inner.generation;
        inner.pending.push(Request {
            id: id.into(),
            text: text.into(),
            context: context.into(),
            created_ms: platform::now_ms(),
            last_notice_ms: platform::now_ms(),
            generation,
            accepted,
            probe: false,
        });
    }

    fn install(&self, url: &str, refresh_before: u64) {
        let id = subscription_id(&self.owner_tag, url, EVENT_NAME);
        let sealed = serde_json::to_string(&Sealed {
            url: url.into(),
            secret: secret(),
        })
        .unwrap();
        self.secrets.set(&id, &sealed).unwrap();
        self.save(&Stored {
            version: 2,
            owner_tag: self.owner_tag.clone(),
            id: id.clone(),
            refresh_before,
        })
        .unwrap();
        lock(&self.inner).live = Some(Live {
            id,
            dest: webhook::parse_destination(url).unwrap(),
            key: vec![9; 32],
            refresh_before,
        });
    }

    fn live_id(&self) -> Option<String> {
        lock(&self.inner).live.as_ref().map(|l| l.id.clone())
    }
}

#[test]
fn subscribe_rejects_bad_params_before_any_network() {
    let t = TempDir::new();
    let s = service(&t.0, Arc::new(MemSecrets::default()));
    let mut cases = vec![];
    for (ptr, v) in [
        ("/name", json!("other.event")),
        ("/cursor", json!("c1")),
        ("/delivery/mode", json!("poll")),
        ("/delivery/url", json!("https://evil.example/hook")),
        ("/delivery/url", json!("http://hooks.openai.com/x")),
        ("/delivery/secret", json!("plain")),
        ("/arguments/extra", json!(1)),
    ] {
        let mut p = params(Some("ABC123"));
        if ptr == "/arguments/extra" {
            p["arguments"]["extra"] = v;
        } else {
            *p.pointer_mut(ptr).unwrap() = v;
        }
        cases.push(p);
    }
    let mut extra = params(None);
    extra["delivery"]["headers"] = json!({});
    cases.push(extra);
    let mut top = params(None);
    top["recipient"] = json!("someone");
    cases.push(top);
    for p in cases {
        assert_eq!(s.subscribe(&p).unwrap_err().code, INVALID_PARAMS, "{p}");
    }
}

#[test]
fn new_subscriptions_need_a_fresh_single_use_code() {
    let _g = lock(&TEST_SERIAL);
    let t = TempDir::new();
    let s = service(&t.0, Arc::new(MemSecrets::default()));
    *lock(&ACTIVATION) = None;
    assert_eq!(s.subscribe(&params(None)).unwrap_err().code, INVALID_PARAMS);
    activate();
    // A wrong code consumes the activation.
    assert!(s.subscribe(&params(Some("ZZZ999"))).is_err());
    assert!(!take_activation("ABC123", platform::now_ms()));
    set_activation(&activation_digest("abc123"), platform::now_ms() - 1);
    assert!(!take_activation("ABC123", platform::now_ms()));
    activate();
    assert!(take_activation(" abc123 ", platform::now_ms()));
}

/// Activation is a process-wide slot; tests that use it run one at a time.
static TEST_SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn verified_subscription_keeps_the_url_out_of_the_state_file() {
    let _g = lock(&TEST_SERIAL);
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let (post, seen) = echo();
    let s = Service::open_with(&t.0, "owner-a", secrets.clone(), post).unwrap();
    activate();
    let r = s.subscribe(&params(Some("abc123"))).unwrap();
    assert_eq!(r["id"], json!(subscription_id("owner-a", URL, EVENT_NAME)));
    assert_eq!(r["cursor"], Value::Null);
    assert_eq!(r["truncated"], false);
    assert!(s.connected());
    let state = fs::read_to_string(t.0.join(STATE_NAME)).unwrap();
    assert!(!state.contains("hooks.openai.com") && !state.contains("private"));
    assert!(!state.contains("whsec_"));
    // The challenge carries no user data.
    let challenge = &lock(&seen)[0];
    assert_eq!(challenge.as_object().unwrap().len(), 2);
    assert_eq!(challenge["type"], "verification");
    // Reopen restores it from the Keychain only.
    drop(s);
    let again = Service::open_with(&t.0, "owner-a", secrets.clone(), offline()).unwrap();
    assert!(again.connected());
    // A tampered Keychain item is not trusted.
    let id = again.live_id().unwrap();
    drop(again);
    let bad = serde_json::to_string(&Sealed {
        url: "https://other.openai.com/x".into(),
        secret: secret(),
    })
    .unwrap();
    secrets.set(&id, &bad).unwrap();
    let tampered = Service::open_with(&t.0, "owner-a", secrets.clone(), offline()).unwrap();
    assert!(!tampered.connected());
    assert!(lock(&secrets.0).is_empty());
    assert!(!t.0.join(STATE_NAME).exists());
}

#[test]
fn missing_keychain_item_or_expiry_is_not_verified() {
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let s = service(&t.0, secrets.clone());
    s.install(URL, now_secs() + 100);
    let id = s.live_id().unwrap();
    drop(s);
    secrets.delete(&id).unwrap();
    let s = service(&t.0, secrets.clone());
    assert!(!s.connected());
    s.install(URL, now_secs() + 100);
    drop(s);
    let s = service(&t.0, secrets.clone());
    assert!(s.connected());
    s.install(URL, now_secs().saturating_sub(1));
    drop(s);
    let s = service(&t.0, secrets.clone());
    assert!(!s.connected());
    assert!(lock(&secrets.0).is_empty(), "expired records are purged");
}

#[test]
fn unsubscribe_during_a_refresh_challenge_is_never_undone() {
    let _g = lock(&TEST_SERIAL);
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (release, release_rx) = mpsc::channel::<()>();
    let release_rx = Mutex::new(release_rx);
    let entered_tx = Mutex::new(entered_tx);
    let events = Arc::new(Mutex::new(0usize));
    let count = events.clone();
    let post: Box<Transport> = Box::new(move |_, _, _, _, _, body| {
        let v: Value = serde_json::from_slice(body).unwrap();
        match v.get("challenge") {
            Some(c) => {
                let _ = lock(&entered_tx).send(());
                let _ = lock(&release_rx).recv();
                Ok(serde_json::to_vec(&json!({ "challenge": c })).unwrap())
            }
            None => {
                *lock(&count) += 1;
                Ok(Vec::new())
            }
        }
    });
    let s = Service::open_with(&t.0, "owner-a", secrets.clone(), post).unwrap();
    s.install(URL, now_secs() + 100);
    let refresh = {
        let s = s.clone();
        thread::spawn(move || s.subscribe(&params(None)))
    };
    entered.recv().unwrap();
    let unsub = {
        let s = s.clone();
        thread::spawn(move || s.unsubscribe(&unsub_params(URL)))
    };
    thread::sleep(Duration::from_millis(50));
    release.send(()).unwrap();
    assert!(refresh.join().unwrap().is_ok());
    assert_eq!(unsub.join().unwrap().unwrap(), json!({}));
    assert!(s.live_id().is_none(), "unsubscribe wins");
    assert!(lock(&secrets.0).is_empty());
    assert!(!t.0.join(STATE_NAME).exists());
    assert!(s.submit("hi", "ctx").is_err());
    assert_eq!(*lock(&events), 0, "no event after unsubscribe");
}

#[test]
fn another_destination_cannot_replace_or_remove_the_subscription() {
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let s = service(&t.0, secrets.clone());
    s.install("https://other.openai.com/hook", now_secs() + 100);
    let err = s.subscribe(&params(Some("ABC123"))).unwrap_err();
    assert_eq!(err.code, INVALID_PARAMS);
    assert_eq!(s.unsubscribe(&unsub_params(URL)).unwrap(), json!({}));
    assert!(s.live_id().is_some(), "other subscription untouched");
    let mut with_secret = unsub_params("https://other.openai.com/hook");
    with_secret["delivery"]["secret"] = json!(secret());
    assert!(s.unsubscribe(&with_secret).is_err());
    assert_eq!(
        s.unsubscribe(&unsub_params("https://other.openai.com/hook"))
            .unwrap(),
        json!({})
    );
    assert!(s.live_id().is_none());
    assert!(lock(&secrets.0).is_empty());
    assert!(!t.0.join(STATE_NAME).exists());
}

#[test]
fn ids_are_scoped_and_other_owners_are_purged() {
    assert_ne!(
        subscription_id("a", URL, EVENT_NAME),
        subscription_id("b", URL, EVENT_NAME)
    );
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let s = service(&t.0, secrets.clone());
    s.install(URL, now_secs() + 100);
    drop(s);
    let other = Service::open_with(&t.0, "owner-b", secrets.clone(), offline()).unwrap();
    assert!(other.live_id().is_none());
    assert!(lock(&secrets.0).is_empty());
}

#[test]
fn submit_needs_a_live_subscription_and_a_2xx() {
    let t = TempDir::new();
    let s = service(&t.0, Arc::new(MemSecrets::default()));
    assert!(s.submit("hi", "ctx").is_err());
    s.install(URL, now_secs().saturating_sub(1));
    assert_eq!(s.status(now_secs()), DotStatus::Expired);
    assert!(s.submit("hi", "ctx").is_err());
    s.install(URL, now_secs() + 100);
    // The offline transport refuses: the request is dropped, not kept.
    assert!(s.submit("hi", "ctx").is_err());
    assert!(lock(&s.inner).pending.is_empty());
}

#[test]
fn accepted_events_carry_only_the_request_and_text() {
    let t = TempDir::new();
    let (post, seen) = echo();
    let s = Service::open_with(&t.0, "owner-a", Arc::new(MemSecrets::default()), post).unwrap();
    s.install(URL, now_secs() + 100);
    s.submit("question", "ctx-secret-owner").unwrap();
    let event = lock(&seen)[0].clone();
    assert_eq!(event["name"], EVENT_NAME);
    assert_eq!(event["data"]["text"], "question");
    assert_eq!(event["data"].as_object().unwrap().len(), 2);
    assert!(!event.to_string().contains("ctx-secret-owner"));
    let id = event["data"]["request_id"].as_str().unwrap();
    assert_eq!(s.fetch(id).as_deref(), Some("question"));
}

#[test]
fn requests_die_with_their_subscription() {
    let t = TempDir::new();
    let s = service(&t.0, Arc::new(MemSecrets::default()));
    s.install(URL, now_secs() + 100);
    s.inject("req_unaccepted", "q", "ctx", false);
    assert!(s.fetch("req_unaccepted").is_none(), "only after a 2xx");
    s.inject("req_1", "q", "ctx", true);
    assert!(s.fetch("req_1").is_some());
    s.unsubscribe(&unsub_params(URL)).unwrap();
    s.install(URL, now_secs() + 100);
    assert!(s.take("req_1").is_none(), "old generation is gone");
    s.inject("req_2", "q", "ctx-2", true);
    lock(&s.inner).live.as_mut().unwrap().refresh_before = now_secs();
    assert!(s.take("req_2").is_none(), "subscription expired");
    assert_eq!(s.expire(), ["ctx-2".to_owned()]);
    assert!(!s.connected());
}

#[test]
fn replies_are_single_use_and_go_to_the_original_chat() {
    let t = TempDir::new();
    let s = service(&t.0, Arc::new(MemSecrets::default()));
    s.install(URL, now_secs() + 100);
    let sink = Recorder::default();
    s.inject("req_1", "question", "ctx-1", true);
    let fetched = handle(
        &s,
        &sink,
        br#"{"op":"fetch","params":{"request_id":"req_1"}}"#,
    );
    assert_eq!(fetched["result"]["text"], "question");
    for bad in [
        &br#"{"op":"fetch","params":{"request_id":"req_2"}}"#[..],
        br#"{"op":"fetch","params":{"request_id":"req_1","to":"x"}}"#,
        br#"{"op":"reply","params":{"request_id":"req_1","text":"a","recipient":"x"}}"#,
        br#"{"op":"reply","params":{"request_id":"req_1","text":"a"},"context":"x"}"#,
        br#"{"op":"send","params":{"text":"a"}}"#,
    ] {
        assert_eq!(handle(&s, &sink, bad)["ok"], false);
    }
    let reply = br#"{"op":"reply","params":{"request_id":"req_1","text":"answer"}}"#;
    assert_eq!(handle(&s, &sink, reply)["result"]["delivery"], "confirmed");
    assert_eq!(handle(&s, &sink, reply)["ok"], false);
    assert_eq!(*lock(&sink.0), [("ctx-1".to_owned(), "answer".to_owned())]);
    assert!(s.take("req_1").is_none());
    s.inject("req_3", "q", "ctx", true);
    let empty = br#"{"op":"reply","params":{"request_id":"req_3","text":"  "}}"#;
    assert_eq!(handle(&s, &sink, empty)["ok"], false);
    assert!(s.fetch("req_3").is_some(), "invalid text does not consume");
}

#[test]
fn mcp_lists_events_and_never_exposes_wx_next() {
    let mut worker = |_: &Value| -> Result<Value, &'static str> { Err("offline") };
    let init = mcp::handle(
        &json!({"id":1,"method":"initialize","params":{}}),
        &mut worker,
    )
    .unwrap();
    assert!(init["result"]["capabilities"]["events"].is_object());
    let tools = mcp::handle(&json!({"id":2,"method":"tools/list"}), &mut worker).unwrap();
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    assert_eq!(names, ["wx_request", "wx_reply"]);
    let call = mcp::handle(
        &json!({"id":5,"method":"tools/call","params":{"name":"wx_reply","arguments":{"request_id":"r","text":"t","to":"x"}}}),
        &mut worker,
    )
    .unwrap();
    assert_eq!(call["result"]["isError"], true);
    let events = mcp::handle(&json!({"id":3,"method":"events/list"}), &mut worker).unwrap();
    assert_eq!(events["result"]["events"][0]["name"], EVENT_NAME);
    let mut failing = |_: &Value| -> Result<Value, &'static str> {
        Ok(json!({"ok":false,"code":SUBSCRIBE_FAILED,"message":"m","data":{"reason":"timeout"}}))
    };
    let sub = mcp::handle(
        &json!({"id":4,"method":"events/subscribe","params":{}}),
        &mut failing,
    )
    .unwrap();
    assert_eq!(sub["error"]["code"], SUBSCRIBE_FAILED);
    assert_eq!(sub["error"]["data"]["reason"], "timeout");
}

#[test]
fn the_mac_probe_goes_the_same_way_but_never_into_wechat() {
    let _g = lock(&TEST_SERIAL);
    let t = TempDir::new();
    let (post, seen) = echo();
    let s = Service::open_with(&t.0, "owner-a", Arc::new(MemSecrets::default()), post).unwrap();
    // Without a live subscription the probe fails without sending.
    s.probe();
    assert!(lock(&seen).is_empty());
    s.install(URL, now_secs() + 100);
    s.probe();
    let event = lock(&seen)[0].clone();
    assert_eq!(event["data"]["text"], PROBE_TEXT);
    let id = event["data"]["request_id"].as_str().unwrap().to_owned();
    // A correlated reply answers it; nothing is delivered to WeChat.
    // A second test while one is pending sends nothing.
    s.probe();
    assert_eq!(lock(&seen).len(), 1);
    // Through MCP, as the tunnel calls it: wx_request, then wx_reply.
    let sink = Recorder::default();
    let mut worker = |req: &Value| Ok(handle(&s, &sink, req.to_string().as_bytes()));
    let fetched = mcp::handle(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "wx_request", "arguments": { "request_id": id } } }),
        &mut worker,
    )
    .unwrap();
    assert_eq!(fetched["result"]["isError"], false);
    let replied = mcp::handle(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "wx_reply", "arguments": { "request_id": id, "text": "ok" } } }),
        &mut worker,
    )
    .unwrap();
    assert_eq!(replied["result"]["isError"], false, "{replied}");
    assert!(replied["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("Nothing was sent to WeChat"));
    let again = mcp::handle(
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": { "name": "wx_reply", "arguments": { "request_id": id, "text": "ok" } } }),
        &mut worker,
    )
    .unwrap();
    assert_eq!(again["result"]["isError"], true, "single use");
    assert!(lock(&sink.0).is_empty());
    // A pending test dies with its subscription.
    s.probe();
    s.unsubscribe(&unsub_params(URL)).unwrap();
    assert!(lock(&s.inner).pending.is_empty());
    s.install(URL, now_secs() + 100);
    // An unanswered probe expires without a WeChat notice.
    s.probe();
    lock(&s.inner).pending[0].created_ms = 0;
    assert!(s.expire().is_empty());
    assert!(lock(&s.inner).pending.is_empty());
    // The request flag from the Mac is taken once.
    ask_probe();
    assert!(take_probe_request());
    assert!(!take_probe_request());
}

#[test]
fn new_requests_do_not_swallow_expiry_notices_before_the_sweep() {
    let t = TempDir::new();
    let (post, _) = echo();
    let s = Service::open_with(&t.0, "owner-a", Arc::new(MemSecrets::default()), post).unwrap();
    s.install(URL, now_secs() + 100);
    s.submit("first", "first-context").unwrap();
    s.probe();
    for request in &mut lock(&s.inner).pending {
        request.created_ms = 0;
    }
    s.submit("next", "next-context").unwrap();
    assert_eq!(s.expire(), ["first-context"]);
    assert!(s.expire().is_empty());
    assert_eq!(lock(&s.inner).pending.len(), 1);
}

#[test]
fn reconnect_only_clears_the_current_dot_subscription_and_requires_a_new_code() {
    let _g = lock(&TEST_SERIAL);
    let t = TempDir::new();
    let secrets = Arc::new(MemSecrets::default());
    let (post, seen) = echo();
    let service = Service::open_with(&t.0, "owner-a", secrets.clone(), post).unwrap();
    activate();
    service.subscribe(&params(Some("abc123"))).unwrap();
    service.submit("pending", "original").unwrap();
    let previous = lock(&seen)[1]["data"]["request_id"]
        .as_str()
        .unwrap()
        .to_owned();
    activate();
    ask_probe();
    ask_reconnect();
    {
        let _busy = lock(&service.lifecycle);
        assert!(!service.reconnect_if_requested());
        assert!(service.connected());
    }
    assert!(service.reconnect_if_requested());
    assert!(!service.connected());
    assert!(!take_probe_request());
    assert!(service.fetch(&previous).is_none());
    assert!(!t.0.join(STATE_NAME).exists());
    assert!(lock(&secrets.0).is_empty());
    assert!(service.subscribe(&params(Some("abc123"))).is_err());
    activate();
    service.subscribe(&params(Some("abc123"))).unwrap();
    assert!(!service.reconnect_if_requested());
    assert!(service.connected());
    assert!(service.take(&previous).is_none());
}

#[test]
fn waiting_notices_exclude_probes_dropped_events_and_completed_requests() {
    let dir = TempDir::new();
    let (post, _) = echo();
    let s = Service::open_with(&dir.0, "owner-a", Arc::new(MemSecrets::default()), post).unwrap();
    s.install(URL, now_secs() + 3600);
    s.inject("owner", "hi", "owner-context", true);
    s.inject("discarded", "hi", "other", false);
    s.probe();
    let now = platform::now_ms();
    let interval = Duration::from_secs(120);
    assert!(s.waiting(now, interval).is_empty());
    assert_eq!(
        s.waiting(now + 120_000, interval),
        [("owner-context".into(), 2)]
    );
    assert!(s.waiting(now + 121_000, interval).is_empty());
    assert!(s.take("owner").is_some());
    assert!(s.waiting(now + 245_000, interval).is_empty());
}
