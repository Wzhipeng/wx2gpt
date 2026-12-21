//! One command approval asked on a managed connection, checked before the
//! phone ever sees it.
//!
//! Only `item/commandExecution/requestApproval` for exactly the running
//! thread and turn, a local command in exactly the chat's folder, with
//! nothing more to grant (no network context, no additional permissions),
//! qualifies, and only when Codex offers a plain one-time `accept` and a
//! way to refuse (`cancel` or `decline`). The answer is
//! always one of those strings: never `acceptForSession`, never an
//! execpolicy amendment, never a lasting rule. The command must be shown
//! exactly as it would run: short enough to send whole, without control
//! or invisible characters, and without anything that looks like a
//! credential or a personal path; otherwise it is declined.

use serde_json::{json, Value};

use crate::redaction;

/// The only server request a managed connection may hold for an answer.
pub const COMMAND_APPROVAL: &str = "item/commandExecution/requestApproval";
/// The event a held request is forwarded as.
pub const APPROVAL_REQUEST: &str = "wx2gpt/approvalRequest";
/// Codex settled a server request itself (answered elsewhere, or the turn
/// ended); a held one can no longer be answered.
pub const REQUEST_RESOLVED: &str = "serverRequest/resolved";
/// Longest command shown on the phone; longer ones are declined, not cut.
pub const MAX_COMMAND_CHARS: usize = 1000;
const MAX_ID: usize = 128;

/// A request that may be shown on the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandApproval {
    /// The JSON-RPC id of the server request, answered exactly once.
    pub request_id: Value,
    pub item_id: String,
    pub command: String,
    refuse: &'static str,
}

impl CommandApproval {
    /// Run the command this once.
    pub fn accept(&self) -> Value {
        json!({ "decision": "accept" })
    }

    pub fn refuse(&self) -> Value {
        json!({ "decision": self.refuse })
    }
}

/// Why a request is declined without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unusable {
    /// Another thread or turn, or ids missing.
    OtherTurn,
    /// Not a local command in the chat's own folder.
    OtherContext,
    /// It would also grant network access or other permissions.
    MorePermissions,
    /// Not the shape this version understands.
    Malformed,
    /// No plain one-time `accept` among the decisions.
    NoOneTimeAccept,
    /// Longer than [`MAX_COMMAND_CHARS`].
    TooLong,
    /// Control or invisible characters: it could not be shown exactly.
    Unprintable,
    /// Looks like it holds a credential or a personal path.
    Sensitive,
}

/// The answer that refuses `params` (a forwarded request's params):
/// `cancel` if offered, else `decline`. `None` if neither is offered, in
/// which case the request is refused as unsupported instead.
pub fn refusal(params: &Value) -> Option<Value> {
    refuse_word(params).map(|word| json!({ "decision": word }))
}

fn refuse_word(params: &Value) -> Option<&'static str> {
    let offered = |word: &str| {
        params
            .get("availableDecisions")
            .and_then(Value::as_array)
            .is_some_and(|d| d.iter().any(|v| v.as_str() == Some(word)))
    };
    ["cancel", "decline"].into_iter().find(|w| offered(w))
}

/// Checks a forwarded request against the turn it must belong to.
pub fn command_approval(
    params: &Value,
    thread_id: &str,
    turn_id: &str,
    cwd: &str,
) -> Result<CommandApproval, Unusable> {
    let id = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty() && s.len() <= MAX_ID)
    };
    if id("threadId") != Some(thread_id) || id("turnId") != Some(turn_id) {
        return Err(Unusable::OtherTurn);
    }
    let request_id = params
        .get("requestId")
        .filter(|v| v.is_u64() || v.as_str().is_some_and(|s| s.len() <= MAX_ID))
        .cloned()
        .ok_or(Unusable::Malformed)?;
    let item_id = id("itemId").ok_or(Unusable::Malformed)?.to_owned();
    if more_permissions(params) {
        return Err(Unusable::MorePermissions);
    }
    let local = params
        .get("environmentId")
        .is_none_or(|e| e.as_str() == Some("local"));
    let command_kind = params
        .get("kind")
        .is_none_or(|k| k.as_str() == Some("command"));
    let same_folder = params
        .get("cwd")
        .and_then(Value::as_str)
        .is_some_and(|c| c.trim_end_matches('/') == cwd.trim_end_matches('/'));
    if !(local && command_kind && same_folder) {
        return Err(Unusable::OtherContext);
    }
    let decisions = params
        .get("availableDecisions")
        .and_then(Value::as_array)
        .ok_or(Unusable::Malformed)?;
    if !decisions.iter().any(|d| d.as_str() == Some("accept")) {
        return Err(Unusable::NoOneTimeAccept);
    }
    let refuse = refuse_word(params).ok_or(Unusable::Malformed)?;
    let command = params
        .get("command")
        .and_then(Value::as_str)
        .filter(|c| !c.trim().is_empty())
        .ok_or(Unusable::Malformed)?;
    shown_exactly(command)?;
    Ok(CommandApproval {
        request_id,
        item_id,
        command: command.to_owned(),
        refuse,
    })
}

/// Anything granted besides running the command once: a network approval
/// context, additional permissions, or another field about permissions,
/// network or sandboxing that this version does not know.
fn more_permissions(params: &Value) -> bool {
    let Some(fields) = params.as_object() else {
        return true;
    };
    fields.iter().any(|(key, value)| {
        let key = key.to_ascii_lowercase();
        let about_access = ["permission", "network", "sandbox", "grant", "policy"]
            .iter()
            .any(|w| key.contains(w));
        // The amendment Codex proposes is only offered; it is never chosen.
        about_access && key != "proposedexecpolicyamendment" && !value.is_null()
    })
}

/// A command the phone can show whole and as is.
fn shown_exactly(command: &str) -> Result<(), Unusable> {
    if command.chars().count() > MAX_COMMAND_CHARS {
        return Err(Unusable::TooLong);
    }
    if command.chars().any(|c| c.is_control() || invisible(c)) {
        return Err(Unusable::Unprintable);
    }
    if redaction::high_risk(command)
        || redaction::secret_in_code(command)
        || redaction::personal_path(command)
    {
        return Err(Unusable::Sensitive);
    }
    Ok(())
}

/// Zero-width, direction and other format characters.
fn invisible(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{061c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e007f}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real request shape (synthetic values).
    fn request(command: &str) -> Value {
        json!({
            "requestId": 7,
            "threadId": "th_1",
            "turnId": "tu_1",
            "itemId": "call_1",
            "approvalId": "ap_1",
            "kind": "command",
            "environmentId": "local",
            "command": command,
            "cwd": "/work/shop",
            "availableDecisions": [
                "accept",
                { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["ls"] } },
                "cancel"
            ],
            "proposedExecpolicyAmendment": ["ls"]
        })
    }

    #[test]
    fn only_a_one_time_accept_or_a_refusal_is_ever_answered() {
        let ok = command_approval(
            &request("/bin/zsh -c 'ls -la'"),
            "th_1",
            "tu_1",
            "/work/shop",
        )
        .unwrap();
        assert_eq!(ok.request_id, json!(7));
        assert_eq!(ok.command, "/bin/zsh -c 'ls -la'");
        assert_eq!(ok.accept(), json!({ "decision": "accept" }));
        assert_eq!(ok.refuse(), json!({ "decision": "cancel" }));
        // Without cancel, decline refuses.
        let mut r = request("ls");
        r["availableDecisions"] = json!(["accept", "decline"]);
        assert_eq!(
            command_approval(&r, "th_1", "tu_1", "/work/shop")
                .unwrap()
                .refuse(),
            json!({ "decision": "decline" })
        );
        assert_eq!(refusal(&r), Some(json!({ "decision": "decline" })));
        // Only session or amendment acceptance: never answered with accept.
        r["availableDecisions"] = json!(["acceptForSession", "cancel"]);
        assert_eq!(
            command_approval(&r, "th_1", "tu_1", "/work/shop"),
            Err(Unusable::NoOneTimeAccept)
        );
        r["availableDecisions"] = json!(["accept"]);
        assert_eq!(
            command_approval(&r, "th_1", "tu_1", "/work/shop"),
            Err(Unusable::Malformed)
        );
        assert_eq!(refusal(&r), None);
    }

    #[test]
    fn another_turn_or_an_unclear_command_is_declined() {
        let r = request("ls");
        assert_eq!(
            command_approval(&r, "th_2", "tu_1", "/work/shop"),
            Err(Unusable::OtherTurn)
        );
        assert_eq!(
            command_approval(&r, "th_1", "tu_0", "/work/shop"),
            Err(Unusable::OtherTurn)
        );
        let mut remote = request("ls");
        remote["environmentId"] = json!("cloud");
        assert_eq!(
            command_approval(&remote, "th_1", "tu_1", "/work/shop"),
            Err(Unusable::OtherContext)
        );
        for (command, why) in [
            ("ls\nrm -rf x", Unusable::Unprintable),
            ("echo \u{202e}txt.exe", Unusable::Unprintable),
            ("ls\u{200b}", Unusable::Unprintable),
            ("ls\u{2028}rm x", Unusable::Unprintable),
            ("ls\u{2029}", Unusable::Unprintable),
            ("ls \u{e0041}", Unusable::Unprintable),
            ("ls\u{2066}x\u{2069}", Unusable::Unprintable),
            (&"x".repeat(MAX_COMMAND_CHARS + 1), Unusable::TooLong),
            ("export API_TOKEN=generic-example-text", Unusable::Sensitive),
            ("cat /Users/someone/notes.txt", Unusable::Sensitive),
            ("   ", Unusable::Malformed),
        ] {
            assert_eq!(
                command_approval(&request(command), "th_1", "tu_1", "/work/shop"),
                Err(why),
                "{command}"
            );
        }
        // Another folder, a missing folder, another kind: not this chat's.
        for (key, value) in [
            ("cwd", json!("/work/other")),
            ("cwd", Value::Null),
            ("kind", json!("fileChange")),
        ] {
            let mut r = request("ls");
            r[key] = value;
            assert_eq!(
                command_approval(&r, "th_1", "tu_1", "/work/shop"),
                Err(Unusable::OtherContext),
                "{key}"
            );
        }
        // Anything more to grant is never granted invisibly.
        for (key, value) in [
            (
                "networkApprovalContext",
                json!({ "host": "example.invalid" }),
            ),
            ("additionalPermissions", json!({ "network": true })),
            ("sandboxPolicy", json!("danger-full-access")),
        ] {
            let mut r = request("ls");
            r[key] = value;
            assert_eq!(
                command_approval(&r, "th_1", "tu_1", "/work/shop"),
                Err(Unusable::MorePermissions),
                "{key}"
            );
        }
        // Null fields and the usual amendment offer do not block a one-time accept.
        let mut r = request("ls");
        r["networkApprovalContext"] = Value::Null;
        assert!(command_approval(&r, "th_1", "tu_1", "/work/shop").is_ok());
        let mut no_id = request("ls");
        no_id["requestId"] = json!({ "nested": true });
        assert_eq!(
            command_approval(&no_id, "th_1", "tu_1", "/work/shop"),
            Err(Unusable::Malformed)
        );
    }
}
