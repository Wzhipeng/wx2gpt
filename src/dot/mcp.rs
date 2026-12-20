use std::io::{BufRead, Read, Write};
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::platform::private_fs;

use super::requests::MAX_TEXT;
use super::socket::{gateway_request, SOCKET_NAME};

const MAX_MCP_LINE: u64 = 1 << 20;

const PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

pub fn tools() -> Value {
    json!([
        {
            "name": "wx_next",
            "description": "Fetch the next pending /dot request sent by the operator from WeChat. Returns an opaque id and the text, or nothing.",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false }
        },
        {
            "name": "wx_reply",
            "description": "Answer a request fetched with wx_next, once. The reply goes only to the WeChat chat that sent it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string" },
                    "text": { "type": "string", "maxLength": MAX_TEXT }
                },
                "required": ["id", "text"],
                "additionalProperties": false
            }
        }
    ])
}

fn tool_result(text: &str, is_error: bool) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

type Gateway<'a> = dyn FnMut(&Value) -> Result<Value, &'static str> + 'a;

fn call_tool(params: Option<&Value>, gw: &mut Gateway<'_>) -> Value {
    let name = params.and_then(|p| p.get("name")).and_then(Value::as_str);
    let args = match params.and_then(|p| p.get("arguments")) {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return tool_result("arguments must be an object", true),
    };
    match name {
        Some("wx_next") => {
            if !args.is_empty() {
                return tool_result("wx_next takes no arguments", true);
            }
            match gw(&json!({ "op": "next" })) {
                Ok(r) if r.get("ok") == Some(&Value::Bool(true)) => match r.get("request") {
                    Some(req @ Value::Object(_)) => tool_result(&req.to_string(), false),
                    _ => tool_result("No pending WeChat request.", false),
                },
                Ok(_) => tool_result("Gateway rejected the request.", true),
                Err(e) => tool_result(e, true),
            }
        }
        Some("wx_reply") => {
            let (Some(id), Some(text)) = (
                args.get("id").and_then(Value::as_str),
                args.get("text").and_then(Value::as_str),
            ) else {
                return tool_result("wx_reply needs string id and text", true);
            };
            if args.len() != 2 {
                return tool_result("wx_reply takes exactly id and text", true);
            }
            match gw(&json!({ "op": "reply", "id": id, "text": text })) {
                Ok(r) if r.get("ok") == Some(&Value::Bool(true)) => {
                    match r.get("delivery").and_then(Value::as_str) {
                        Some("confirmed") => {
                            tool_result("Reply delivered (confirmed by WeChat).", false)
                        }
                        Some("uncertain") => tool_result(
                            "Reply sent, but delivery is uncertain. It will not be retried.",
                            false,
                        ),
                        _ => tool_result("Reply delivery failed. It will not be retried.", true),
                    }
                }
                Ok(r) => {
                    let reason = match r.get("error").and_then(Value::as_str) {
                        Some("not_fetched") => "request was not fetched with wx_next",
                        Some("unknown_or_expired") => {
                            "unknown, expired or already answered request"
                        }
                        Some("bad_text") => "text must be non-empty and at most 4000 bytes",
                        _ => "request rejected",
                    };
                    tool_result(&format!("Rejected: {reason}."), true)
                }
                Err(e) => tool_result(e, true),
            }
        }
        _ => tool_result("unknown tool", true),
    }
}

/// Handles one MCP JSON-RPC message; `None` for notifications and responses.
pub fn mcp_handle(msg: &Value, gw: &mut Gateway<'_>) -> Option<Value> {
    let method = msg.get("method").and_then(Value::as_str)?;
    let id = msg.get("id")?.clone();
    let result = match method {
        "initialize" => {
            let asked = msg
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str);
            let version = asked
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "wx2gpt-dot", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Call wx_next to fetch a pending WeChat /dot request, then wx_reply once with its id."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools() })),
        "tools/call" => Ok(call_tool(msg.get("params"), gw)),
        _ => Err(()),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err(()) => {
            json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "method not found" } })
        }
    })
}

/// `wx2gpt dot-mcp DIR`: stdio MCP server. Only MCP JSON goes to stdout.
pub fn mcp_main(dir: &Path) -> Result<(), String> {
    private_fs::check_private_dir(dir).map_err(str::to_owned)?;
    let path = dir.join(SOCKET_NAME);
    let mut gw = |req: &Value| gateway_request(&path, req);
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
            Ok(msg) => mcp_handle(&msg, &mut gw),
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
