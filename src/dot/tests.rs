use super::mcp::mcp_handle;
use super::requests::{MAX_PENDING, TTL_MS};
use super::socket::handle_socket_request;
use crate::platform::lock;
use crate::wechat::Delivery;
use serde_json::{json, Value};

use super::*;
use std::sync::Mutex;

#[derive(Default)]
struct MockSink(Mutex<Vec<(String, String)>>);

impl Sink for MockSink {
    fn deliver(&self, context: &str, text: &str) -> Delivery {
        lock(&self.0).push((context.into(), text.into()));
        Delivery::Confirmed
    }
}

fn req(hub: &Hub, sink: &MockSink, v: Value, now: u64) -> Value {
    handle_socket_request(hub, sink, v.to_string().as_bytes(), now)
}

#[test]
fn hub_lifecycle_and_isolation() {
    let hub = Hub::new();
    let sink = MockSink::default();
    let id = hub.enqueue("q".into(), "ctx".into(), 0).unwrap();

    // Unsolicited reply before fetch is rejected.
    let r = req(
        &hub,
        &sink,
        json!({ "op": "reply", "id": id, "text": "a" }),
        1,
    );
    assert_eq!(r["error"], "not_fetched");

    let r = req(&hub, &sink, json!({ "op": "next" }), 1);
    assert_eq!(r["request"]["id"], id.as_str());
    assert_eq!(
        req(&hub, &sink, json!({ "op": "next" }), 1)["request"],
        Value::Null
    );

    // Recipient/route injection is rejected by shape.
    let r = req(
        &hub,
        &sink,
        json!({ "op": "reply", "id": id, "text": "a", "to": "x" }),
        2,
    );
    assert_eq!(r["error"], "bad_request");
    assert_eq!(
        req(
            &hub,
            &sink,
            json!({ "op": "reply", "id": id, "text": " " }),
            2
        )["error"],
        "bad_text"
    );

    let r = req(
        &hub,
        &sink,
        json!({ "op": "reply", "id": id, "text": "answer" }),
        2,
    );
    assert_eq!(r["delivery"], "confirmed");
    assert_eq!(
        *lock(&sink.0),
        vec![("ctx".to_owned(), "answer".to_owned())]
    );

    // Duplicate and forged ids are rejected.
    assert_eq!(
        req(
            &hub,
            &sink,
            json!({ "op": "reply", "id": id, "text": "again" }),
            3
        )["error"],
        "unknown_or_expired"
    );
    assert_eq!(
        req(
            &hub,
            &sink,
            json!({ "op": "reply", "id": "nope", "text": "x" }),
            3
        )["error"],
        "unknown_or_expired"
    );
    assert_eq!(lock(&sink.0).len(), 1);
}

#[test]
fn hub_ttl_and_capacity() {
    let hub = Hub::new();
    let sink = MockSink::default();
    let id = hub.enqueue("q".into(), "ctx".into(), 0).unwrap();
    assert!(hub.next(1).is_some());
    let r = req(
        &hub,
        &sink,
        json!({ "op": "reply", "id": id, "text": "late" }),
        TTL_MS,
    );
    assert_eq!(r["error"], "unknown_or_expired");
    assert_eq!(hub.expire(TTL_MS), vec!["ctx".to_owned()]);
    for _ in 0..MAX_PENDING {
        hub.enqueue("q".into(), "c".into(), 0).unwrap();
    }
    assert!(hub.enqueue("q".into(), "c".into(), 0).is_err());
    assert!(sink.0.lock().unwrap().is_empty());
}

#[test]
fn mcp_surface() {
    let mut calls: Vec<Value> = Vec::new();
    let mut gw = |r: &Value| -> Result<Value, &'static str> {
        calls.push(r.clone());
        Ok(json!({ "ok": true, "delivery": "uncertain", "request": null }))
    };
    let init = mcp_handle(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": { "protocolVersion": "2025-03-26" } }),
        &mut gw,
    )
    .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert!(mcp_handle(
        &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        &mut gw
    )
    .is_none());

    let list = mcp_handle(
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        &mut gw,
    )
    .unwrap();
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["wx_next", "wx_reply"]);
    let props = &list["result"]["tools"][1]["inputSchema"]["properties"];
    assert_eq!(props.as_object().unwrap().len(), 2);

    let call = |args: Value| json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "wx_reply", "arguments": args } });
    let r = mcp_handle(
        &call(json!({ "id": "x", "text": "t", "to": "someone" })),
        &mut gw,
    )
    .unwrap();
    assert_eq!(r["result"]["isError"], true);
    let r = mcp_handle(&call(json!({ "id": "x", "text": "t" })), &mut gw).unwrap();
    assert_eq!(r["result"]["isError"], false);
    assert!(r["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("uncertain"));

    let r = mcp_handle(
        &json!({ "jsonrpc": "2.0", "id": 4, "method": "codex/run" }),
        &mut gw,
    )
    .unwrap();
    assert_eq!(r["error"]["code"], -32601);
    assert_eq!(
        calls,
        vec![json!({ "op": "reply", "id": "x", "text": "t" })]
    );
}

#[test]
fn tied_requests_are_fifo_and_clock_rollback_expires_them() {
    let hub = Hub::new();
    let a = hub.enqueue("first".into(), "a".into(), 10).unwrap();
    let b = hub.enqueue("second".into(), "b".into(), 10).unwrap();
    assert_eq!(hub.next(10), Some((a.clone(), "first".into())));
    assert_eq!(hub.next(10), Some((b, "second".into())));
    assert!(hub.take_for_reply(&a, 9).is_err());
    assert_eq!(hub.expire(9), vec!["a", "b"]);
}
