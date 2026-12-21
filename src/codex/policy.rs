//! Thread settings for the desktop default chat when it may use tools.
//!
//! Three levels exist beside the text-only managed chat (`protocol`):
//! - `Mac`: the whole Mac as this user (`danger-full-access`, no approvals).
//! - `Workspace`: writes in the chat's own folder and the temporary folders
//!   Codex allows (`workspace-write`, no approvals). Extra roots and network
//!   from local settings are overridden off for this thread and checked in
//!   the reply. Reads are not confined.
//! - `FollowCodex`: no sandbox or approval policy is sent, so Codex applies
//!   the local settings. Approvals are never granted from here: wx2gpt
//!   refuses every server request.
//!
//! Each start is ephemeral and in the given folder, without text-only
//! instructions, isolated tools or an empty environment list (which would
//! turn tools off). The reply must echo what was asked before any message
//! is sent; anything unknown or missing fails closed.

use serde_json::{json, Value};

/// How much a tools-enabled default chat may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolPolicy {
    Mac,
    Workspace,
    FollowCodex,
}

impl ToolPolicy {
    /// A stable name for access checks and saved settings.
    pub fn tag(self) -> &'static str {
        match self {
            ToolPolicy::Mac => "mac",
            ToolPolicy::Workspace => "workspace",
            ToolPolicy::FollowCodex => "codex",
        }
    }
}

/// The sandbox Codex reported for a started thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sandbox {
    ReadOnly,
    WorkspaceWrite,
    FullAccess,
}

/// A verified start: the thread and what it may actually do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    pub thread_id: String,
    pub sandbox: Sandbox,
    /// Whether Codex may ask for approvals, which wx2gpt always refuses.
    pub asks_approval: bool,
}

pub fn tool_start_params(cwd: &str, policy: ToolPolicy) -> Value {
    let mut p = json!({ "cwd": cwd, "ephemeral": true });
    let fixed = match policy {
        ToolPolicy::Mac => Some("danger-full-access"),
        ToolPolicy::Workspace => Some("workspace-write"),
        ToolPolicy::FollowCodex => None,
    };
    if let Some(sandbox) = fixed {
        p["sandbox"] = json!(sandbox);
        p["approvalPolicy"] = json!("never");
    }
    if policy == ToolPolicy::Workspace {
        // Local settings may add writable roots or network to every
        // workspace-write thread; this one overrides just those two.
        p["config"] = json!({
            "sandbox_workspace_write.writable_roots": [],
            "sandbox_workspace_write.network_access": false,
        });
    }
    p
}

/// The kind of a well-formed sandbox. Extra writable roots and network are
/// Codex settings; only [`confined`] decides whether they are allowed.
fn sandbox(r: &Value) -> Option<Sandbox> {
    let s = r.get("sandbox")?;
    match s.get("type")?.as_str()? {
        "readOnly" => Some(Sandbox::ReadOnly),
        "dangerFullAccess" => Some(Sandbox::FullAccess),
        "workspaceWrite" => {
            let roots_ok = match s.get("writableRoots") {
                None | Some(Value::Null) => true,
                Some(Value::Array(a)) => a.iter().all(Value::is_string),
                Some(_) => false,
            };
            let network_ok = matches!(
                s.get("networkAccess"),
                None | Some(Value::Null) | Some(Value::Bool(_))
            );
            (roots_ok && network_ok).then_some(Sandbox::WorkspaceWrite)
        }
        _ => None,
    }
}

/// No writable folder beyond the chat folder and what Codex always allows
/// (such as temporary folders), and no network.
fn confined(r: &Value) -> bool {
    let no_roots = match r.pointer("/sandbox/writableRoots") {
        None | Some(Value::Null) => true,
        Some(Value::Array(a)) => a.is_empty(),
        Some(_) => false,
    };
    let no_network = matches!(
        r.pointer("/sandbox/networkAccess"),
        None | Some(Value::Null) | Some(Value::Bool(false))
    );
    no_roots && no_network
}

/// `Some(asks)` for a known approval policy in either spelling.
fn approval(r: &Value) -> Option<bool> {
    match r.get("approvalPolicy")?.as_str()? {
        "never" => Some(false),
        "untrusted" | "unlessTrusted" | "on-failure" | "onFailure" | "on-request" | "onRequest" => {
            Some(true)
        }
        _ => None,
    }
}

fn thread_id(r: &Value) -> Option<String> {
    r.pointer("/thread/id")
        .and_then(Value::as_str)
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        })
        .map(str::to_owned)
}

/// Checks a thread/start reply against what `policy` asked for.
pub fn verify_tool_start(r: &Value, cwd: &str, policy: ToolPolicy) -> Option<Started> {
    if r.pointer("/thread/ephemeral") != Some(&Value::Bool(true))
        || r.pointer("/thread/cwd").and_then(Value::as_str) != Some(cwd)
    {
        return None;
    }
    let sandbox = sandbox(r)?;
    let asks_approval = approval(r)?;
    let expected = match policy {
        ToolPolicy::Mac => Some(Sandbox::FullAccess),
        ToolPolicy::Workspace => Some(Sandbox::WorkspaceWrite),
        ToolPolicy::FollowCodex => None,
    };
    if expected.is_some_and(|e| e != sandbox || asks_approval)
        || (policy == ToolPolicy::Workspace && !confined(r))
    {
        return None;
    }
    Some(Started {
        thread_id: thread_id(r)?,
        sandbox,
        asks_approval,
    })
}

/// The event a managed session receives after an approval request was
/// refused, so the chat can say why a step did not happen.
pub const APPROVAL_DECLINED: &str = "wx2gpt/approvalDeclined";

/// Server requests that ask for an approval. They are refused like every
/// server request; the chat says why.
pub fn is_approval_request(method: &str) -> bool {
    method.ends_with("Approval")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(sandbox: Value, approval: &str) -> Value {
        json!({
            "thread": { "id": "th_1", "cwd": "/w", "ephemeral": true },
            "sandbox": sandbox,
            "approvalPolicy": approval
        })
    }

    #[test]
    fn start_params_ask_for_exactly_the_level() {
        let mac = tool_start_params("/w", ToolPolicy::Mac);
        assert_eq!(mac["sandbox"], "danger-full-access");
        assert_eq!(mac["approvalPolicy"], "never");
        let ws = tool_start_params("/w", ToolPolicy::Workspace);
        assert_eq!(ws["sandbox"], "workspace-write");
        assert_eq!(
            ws["config"],
            json!({
                "sandbox_workspace_write.writable_roots": [],
                "sandbox_workspace_write.network_access": false,
            }),
            "only roots and network are overridden"
        );
        let follow = tool_start_params("/w", ToolPolicy::FollowCodex);
        assert!(follow.get("sandbox").is_none() && follow.get("approvalPolicy").is_none());
        for p in [&mac, &follow] {
            assert!(
                p.get("config").is_none(),
                "other levels keep local settings"
            );
        }
        for p in [mac, ws, follow] {
            assert_eq!(p["ephemeral"], true);
            assert_eq!(p["cwd"], "/w");
            for absent in [
                "isolatedDynamicTools",
                "environments",
                "baseInstructions",
                "developerInstructions",
            ] {
                assert!(p.get(absent).is_none(), "{absent}");
            }
        }
    }

    #[test]
    fn fixed_levels_must_be_echoed_exactly() {
        let full = reply(json!({ "type": "dangerFullAccess" }), "never");
        assert_eq!(
            verify_tool_start(&full, "/w", ToolPolicy::Mac).map(|s| s.sandbox),
            Some(Sandbox::FullAccess)
        );
        assert!(verify_tool_start(&full, "/w", ToolPolicy::Workspace).is_none());
        let ws = reply(
            json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false }),
            "never",
        );
        assert!(verify_tool_start(&ws, "/w", ToolPolicy::Workspace).is_some());
        assert!(
            verify_tool_start(&ws, "/w", ToolPolicy::Mac).is_none(),
            "never a silent downgrade"
        );
        for bad in [
            json!({ "type": "workspaceWrite", "writableRoots": ["/elsewhere"] }),
            json!({ "type": "workspaceWrite", "networkAccess": true }),
            json!({ "type": "workspaceWrite", "writableRoots": "/x" }),
        ] {
            assert!(
                verify_tool_start(&reply(bad.clone(), "never"), "/w", ToolPolicy::Workspace)
                    .is_none(),
                "{bad}"
            );
        }
        let asking = reply(json!({ "type": "dangerFullAccess" }), "on-request");
        assert!(verify_tool_start(&asking, "/w", ToolPolicy::Mac).is_none());
        for (ptr, val) in [
            ("/thread/ephemeral", json!(false)),
            ("/thread/cwd", json!("/x")),
            ("/thread/id", json!("../x")),
        ] {
            let mut r = full.clone();
            *r.pointer_mut(ptr).unwrap() = val;
            assert!(
                verify_tool_start(&r, "/w", ToolPolicy::Mac).is_none(),
                "{ptr}"
            );
        }
    }

    #[test]
    fn following_codex_accepts_known_settings_only() {
        for (sandbox, approval, expect) in [
            (
                json!({ "type": "readOnly" }),
                "never",
                (Sandbox::ReadOnly, false),
            ),
            (
                json!({ "type": "workspaceWrite" }),
                "onRequest",
                (Sandbox::WorkspaceWrite, true),
            ),
            (
                json!({ "type": "dangerFullAccess" }),
                "untrusted",
                (Sandbox::FullAccess, true),
            ),
            (
                json!({ "type": "workspaceWrite" }),
                "on-failure",
                (Sandbox::WorkspaceWrite, true),
            ),
        ] {
            let started =
                verify_tool_start(&reply(sandbox, approval), "/w", ToolPolicy::FollowCodex)
                    .expect("known settings");
            assert_eq!((started.sandbox, started.asks_approval), expect);
        }
        for (sandbox, approval) in [
            (json!({ "type": "externalSandbox" }), "never"),
            (json!({ "type": "readOnly" }), "granular"),
            (json!(null), "never"),
            (json!({ "type": "readOnly" }), ""),
        ] {
            assert!(
                verify_tool_start(&reply(sandbox, approval), "/w", ToolPolicy::FollowCodex)
                    .is_none()
            );
        }
        // Local settings may add folders and network; only their shape is
        // checked.
        let wide =
            json!({ "type": "workspaceWrite", "writableRoots": ["/data"], "networkAccess": true });
        assert!(verify_tool_start(&reply(wide, "never"), "/w", ToolPolicy::FollowCodex).is_some());
        for bad in [
            json!({ "type": "workspaceWrite", "writableRoots": "/x" }),
            json!({ "type": "workspaceWrite", "writableRoots": [7] }),
            json!({ "type": "workspaceWrite", "networkAccess": "yes" }),
        ] {
            assert!(
                verify_tool_start(&reply(bad.clone(), "never"), "/w", ToolPolicy::FollowCodex)
                    .is_none(),
                "{bad}"
            );
        }
        let mut missing = reply(json!({ "type": "readOnly" }), "never");
        missing.as_object_mut().unwrap().remove("approvalPolicy");
        assert!(verify_tool_start(&missing, "/w", ToolPolicy::FollowCodex).is_none());
        let mut object = reply(json!({ "type": "readOnly" }), "never");
        object["approvalPolicy"] = json!({ "granular": {} });
        assert!(verify_tool_start(&object, "/w", ToolPolicy::FollowCodex).is_none());
    }

    #[test]
    fn approval_requests_are_recognized() {
        for m in [
            "item/commandExecution/requestApproval",
            "item/fileChange/requestApproval",
            "execCommandApproval",
            "applyPatchApproval",
        ] {
            assert!(is_approval_request(m), "{m}");
        }
        assert!(!is_approval_request("item/tool/call"));
    }
}
