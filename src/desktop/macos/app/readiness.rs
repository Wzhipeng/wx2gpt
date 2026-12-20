//! Local availability only. Never send a model prompt or store account details.
use crate::{codex, desktop::Profile, redaction};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use crate::desktop::macos::Controller;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(in crate::desktop::macos) enum Status {
    #[default]
    Checking,
    Missing,
    SignIn,
    Unavailable,
    Ready,
}

impl Status {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checking => "Checking Codex…",
            Self::Missing => "Install ChatGPT",
            Self::SignIn => "Sign in to Codex",
            Self::Unavailable => "Check Codex",
            Self::Ready => "Codex ready",
        }
    }

    pub fn guidance(self) -> &'static str {
        match self {
            Self::Checking => "Checking the local Codex account. No messages will be sent.",
            Self::Missing => {
                "Install an up-to-date ChatGPT app in Applications, then sign in to Codex."
            }
            Self::SignIn => "Open ChatGPT on this Mac and sign in to Codex, then check again.",
            Self::Unavailable => "Open or update ChatGPT, confirm Codex works and try again.",
            Self::Ready => {
                "The local account is available. Test a reply in WeChat to check the model."
            }
        }
    }
}

fn account_status(reply: &Value) -> Status {
    if reply.get("account").is_some_and(Value::is_object) || reply["requiresOpenaiAuth"] == false {
        Status::Ready
    } else if reply["requiresOpenaiAuth"] == true {
        Status::SignIn
    } else {
        Status::Unavailable
    }
}

#[derive(Default)]
pub(in crate::desktop::macos) struct Check {
    pub status: Status,
    pub titles: HashMap<String, String>,
}

fn inspect(profile: &Profile) -> Check {
    let mut result = Check::default();
    if !Path::new(codex::CODEX_BIN).is_file() {
        result.status = Status::Missing;
        return result;
    }
    result.status = Status::Unavailable;
    let Ok(conn) = codex::Connection::spawn(false) else {
        return result;
    };
    if let Ok(reply) = conn.call(
        "account/read",
        json!({"refreshToken": false}),
        Duration::from_secs(8),
    ) {
        result.status = account_status(&reply);
    }
    let grants = profile.active_grants();
    if result.status == Status::Ready && !grants.is_empty() {
        // Titles are optional display details. Access always uses the original UUID and path.
        let _ = codex::list_index(&conn, |entry| {
            if let (Some(id), Some(cwd)) = (entry["id"].as_str(), entry["cwd"].as_str()) {
                if grants.iter().any(|g| g.thread_id == id && g.cwd == cwd)
                    && !codex::is_archived(entry)
                {
                    if let Some(title) = ["name", "title"]
                        .iter()
                        .find_map(|k| entry[*k].as_str().filter(|s| !s.trim().is_empty()))
                    {
                        result
                            .titles
                            .insert(id.into(), redaction::terminal_safe(title, 70));
                    }
                }
            }
            result.titles.len() < grants.len()
        });
    }
    result
}

impl Controller {
    pub(in crate::desktop::macos) fn check_codex(&self) {
        let profile = self.meta();
        let (tx, rx) = mpsc::channel();
        self.core_mut().check = Check::default();
        self.core_mut().pending_check = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(inspect(&profile));
        });
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn poll_check(&self) {
        let result = self.core().pending_check.as_ref().map(|rx| rx.try_recv());
        match result {
            Some(Ok(check)) => self.core_mut().check = check,
            Some(Err(mpsc::TryRecvError::Disconnected)) => {
                self.core_mut().check = Check {
                    status: Status::Unavailable,
                    ..Check::default()
                };
            }
            _ => return,
        }
        self.core_mut().pending_check = None;
        self.refresh_menu(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_check_distinguishes_logged_out_from_unavailable() {
        assert_eq!(
            account_status(&json!({"account":null,"requiresOpenaiAuth":true})),
            Status::SignIn
        );
        assert_eq!(
            account_status(&json!({"account":{"type":"chatgpt"}})),
            Status::Ready
        );
        assert_eq!(
            account_status(&json!({"requiresOpenaiAuth":false})),
            Status::Ready
        );
        assert_eq!(account_status(&json!({})), Status::Unavailable);
    }
}
