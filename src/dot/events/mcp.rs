//! `wx2gpt dot-events`: stdio MCP server for a user-configured private
//! OpenAI MCP Tunnel. It relays to the running desktop worker over the
//! owner-only event socket. Separate from the legacy `dot-mcp DIR`; it never
//! exposes `wx_next` or any queue browsing.

use std::io::{BufRead, Read, Write};
use std::path::Path;

use serde_json::{json, Map, Value};

use super::super::requests::MAX_TEXT;
use super::super::socket::gateway_request;
use super::{EVENT_NAME, SOCKET_NAME};
use crate::platform::private_fs;

const MAX_MCP_LINE: u64 = 1 << 20;
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub fn tools() -> Value {
    json!([
        {
            "name": "wx_request",
            "description": "Read the text of one wx.requested event by its request_id. Only requests sent to this subscription and not yet answered are available.",
            "inputSchema": {
                "type": "object",
                "properties": { "request_id": { "type": "string" } },
                "required": ["request_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "wx_reply",
            "description": "Answer one wx.requested event, once. The reply goes only to the WeChat chat that sent it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "request_id": { "type": "string" },
                    "text": { "type": "string", "maxLength": MAX_TEXT }
                },
                "required": ["request_id", "text"],
                "additionalProperties": false
            }
        }
    ])
}

pub fn events() -> Value {
    json!([{
        "name": EVENT_NAME,
        "description": "A /dot request the paired owner sent from WeChat. Answer it once with wx_reply.",
        "delivery": ["webhook"],
        "inputSchema": {
            "type": "object",
            "properties": {
                "activation_code": {
                    "type": "string",
                    "description": "One-time code shown in wx2gpt on the Mac. Needed for a new subscription, not for a refresh."
                }
            },
            "additionalProperties": false
        },
        "payloadSchema": {
            "type": "object",
            "properties": {
                "request_id": { "type": "string" },
                "text": { "type": "string" }
            },
            "required": ["request_id", "text"],
            "additionalProperties": false
        }
    }])
}

fn tool_result(text: &str, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

type Worker<'a> = dyn FnMut(&Value) -> Result<Value, &'static str> + 'a;

fn call_tool(params: Option<&Value>, worker: &mut Worker<'_>) -> Value {
    let name = params.and_then(|p| p.get("name")).and_then(Value::as_str);
    let args = match params.and_then(|p| p.get("arguments")) {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return tool_result("arguments must be an object", true),
    };
    let id = args.get("request_id").and_then(Value::as_str);
    match (name, id) {
        (Some("wx_request"), Some(id)) if args.len() == 1 => {
            match worker(&json!({ "op": "fetch", "params": { "request_id": id } })) {
                Ok(r) if r["ok"] == true => tool_result(&r["result"].to_string(), false),
                Ok(_) => tool_result("Unknown, expired or answered request.", true),
                Err(e) => tool_result(e, true),
            }
        }
        (Some("wx_reply"), Some(id)) if args.len() == 2 => {
            let Some(text) = args.get("text").and_then(Value::as_str) else {
                return tool_result("wx_reply needs request_id and text", true);
            };
            let req = json!({ "op": "reply", "params": { "request_id": id, "text": text } });
            match worker(&req) {
                Ok(r) if r["ok"] == true => match r["result"]["delivery"].as_str() {
                    Some("confirmed") => {
                        tool_result("Reply delivered (confirmed by WeChat).", false)
                    }
                    Some("test") => tool_result(
                        "Connection test answered. Nothing was sent to WeChat.",
                        false,
                    ),
                    Some("uncertain") => tool_result(
                        "Reply sent, but delivery is uncertain. It will not be retried.",
                        false,
                    ),
                    _ => tool_result("Reply delivery failed. It will not be retried.", true),
                },
                Ok(_) => tool_result(
                    "Rejected: unknown, expired or already answered request, or invalid text.",
                    true,
                ),
                Err(e) => tool_result(e, true),
            }
        }
        _ => tool_result("unknown tool or invalid arguments", true),
    }
}

fn relay(op: &str, params: Option<&Value>, worker: &mut Worker<'_>) -> Result<Value, Value> {
    let req = json!({ "op": op, "params": params.cloned().unwrap_or(Value::Null) });
    match worker(&req) {
        Ok(r) if r["ok"] == true => Ok(r["result"].clone()),
        Ok(r) => {
            let mut error = json!({
                "code": r["code"].as_i64().unwrap_or(-32603),
                "message": r["message"].as_str().unwrap_or("request failed"),
            });
            if !r["data"].is_null() {
                error["data"] = r["data"].clone();
            }
            Err(error)
        }
        Err(e) => Err(json!({ "code": -32603, "message": e })),
    }
}

/// Handles one MCP JSON-RPC message; `None` for notifications and responses.
pub fn handle(msg: &Value, worker: &mut Worker<'_>) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id")?.clone();
    let params = msg.get("params");
    let result: Result<Value, Value> = match method {
        "initialize" => {
            let asked = msg
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": {}, "events": {} },
                "serverInfo": { "name": "wx2gpt-dot-events", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Subscribe to wx.requested with the one-time activation code from wx2gpt on the Mac. Answer each event once with wx_reply."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => Ok(call_tool(params, worker)),
        "events/list" => Ok(json!({ "events": events() })),
        "events/subscribe" => relay("subscribe", params, worker),
        "events/unsubscribe" => relay("unsubscribe", params, worker),
        _ => Err(json!({ "code": -32601, "message": "method not found" })),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
    })
}

/// Runs the stdio loop. Only MCP JSON goes to stdout.
pub fn main_in(dir: &Path) -> Result<(), String> {
    private_fs::check_private_dir(dir).map_err(str::to_owned)?;
    let path = dir.join(SOCKET_NAME);
    let mut worker = |req: &Value| {
        gateway_request(&path, req)
            .map_err(|_| "wx2gpt is not running with Dot enabled on this Mac")
    };
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut stdout = std::io::stdout();
    loop {
        let mut line = Vec::new();
        let n = (&mut input)
            .take(MAX_MCP_LINE + 1)
            .read_until(b'\n', &mut line)
            .map_err(|_| "stdin read failed".to_owned())?;
        if n == 0 {
            return Ok(());
        }
        if line.len() as u64 > MAX_MCP_LINE {
            return Err("MCP message too large".into());
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let resp = match serde_json::from_slice::<Value>(&line) {
            Ok(msg) => handle(&msg, &mut worker),
            Err(_) => Some(
                json!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": "parse error" } }),
            ),
        };
        if let Some(r) = resp {
            let mut out = serde_json::to_vec(&r).map_err(|_| "encode failed".to_owned())?;
            out.push(b'\n');
            stdout
                .write_all(&out)
                .and_then(|_| stdout.flush())
                .map_err(|_| "stdout write failed".to_owned())?;
        }
    }
}
