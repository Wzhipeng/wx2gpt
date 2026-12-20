//! Discover, grant and revoke individual desktop conversations.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use objc2::MainThreadOnly;
use objc2_app_kit::{NSAlert, NSAlertStyle, NSButton, NSPopUpButton, NSTextField, NSView};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use serde_json::Value;

use crate::codex::{self, Connection};
use crate::desktop;
use crate::gateway::config;
use crate::platform::{self, lock};
use crate::redaction;

use super::{Controller, FIRST_BUTTON, STATE_ON};

const MAX_CONVERSATIONS: usize = 2000;

const GRANT_WARNING: &str = "This conversation keeps its ORIGINAL Codex permissions, including any tool use and file writes it was allowed. \
Anything sent from WeChat with /ask or /use runs there with those permissions.\n\n\
Replies are status-only unless you enable filtered text replies below.";

#[derive(Clone)]
pub(super) struct Conversation {
    id: String,
    cwd: String,
    label: String,
    project: String,
}

pub(super) type InventorySlot = Arc<Mutex<Option<Result<Vec<Conversation>, &'static str>>>>;

fn load_conversations() -> Result<Vec<Conversation>, &'static str> {
    let conn = Connection::spawn(false).map_err(|_| "Codex is unavailable")?;
    let mut out = Vec::new();
    codex::list_index(&conn, |t| {
        let id = t.get("id").and_then(Value::as_str);
        let cwd = t.get("cwd").and_then(Value::as_str);
        if let (Some(id), Some(cwd)) = (id, cwd) {
            if platform::canonical_uuid(id)
                && !codex::is_archived(t)
                && config::real_canon(cwd).as_deref() == Some(cwd)
            {
                let name = ["name", "title"]
                    .iter()
                    .find_map(|k| {
                        t.get(*k)
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                    })
                    .map(|s| redaction::terminal_safe(s, 60))
                    .unwrap_or_else(|| "(untitled)".to_owned());
                let project = Path::new(cwd)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| redaction::terminal_safe(s, 40))
                    .unwrap_or_default();
                out.push(Conversation {
                    id: id.to_owned(),
                    cwd: cwd.to_owned(),
                    // NSPopUpButton coalesces identical titles. Keep every index unique.
                    label: format!(
                        "{} · {project} · {name}  ({})",
                        out.len() + 1,
                        &id[id.len() - 6..]
                    ),
                    project,
                });
            }
        }
        out.len() < MAX_CONVERSATIONS
    })
    .map_err(|_| "could not list Codex conversations")?;
    Ok(out)
}

impl Controller {
    pub(super) fn begin_grant(&self) {
        if self.worker_running() {
            self.alert(
                "Stop wx2gpt first",
                "Project grants can only change while wx2gpt is stopped.",
                false,
            );
            return;
        }
        if self.core().inventory.is_some() {
            return;
        }
        let slot: InventorySlot = Arc::new(Mutex::new(None));
        self.core_mut().inventory = Some(slot.clone());
        thread::spawn(move || {
            let r = load_conversations();
            *lock(&slot) = Some(r);
        });
        self.refresh_menu(true);
    }

    pub(super) fn poll_inventory(&self) {
        let Some(slot) = self.core().inventory.clone() else {
            return;
        };
        let Some(result) = lock(&slot).take() else {
            return;
        };
        self.core_mut().inventory = None;
        self.refresh_menu(true);
        match result {
            Err(e) => {
                self.alert("Could not load conversations", e, false);
            }
            Ok(list) if list.is_empty() => {
                self.alert("No conversations", "No local, non-archived Codex conversations with an existing folder were found.", false);
            }
            Ok(list) => self.grant_dialog(&list),
        }
    }

    fn grant_dialog(&self, list: &[Conversation]) {
        if self.worker_running() {
            return;
        }
        let mtm = self.mtm();
        let view = NSView::initWithFrame(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(380.0, 96.0)),
        );
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            mtm.alloc(),
            NSRect::new(NSPoint::new(0.0, 64.0), NSSize::new(380.0, 28.0)),
            false,
        );
        for c in list {
            popup.addItemWithTitle(&NSString::from_str(&c.label));
        }
        let alias = NSTextField::new(mtm);
        alias.setFrame(NSRect::new(
            NSPoint::new(0.0, 34.0),
            NSSize::new(200.0, 24.0),
        ));
        alias.setPlaceholderString(Some(&NSString::from_str("alias, e.g. web")));
        let text_replies = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str("Send filtered text replies (default: status only)"),
                None,
                None,
                mtm,
            )
        };
        text_replies.setFrame(NSRect::new(
            NSPoint::new(0.0, 4.0),
            NSSize::new(380.0, 22.0),
        ));
        view.addSubview(&popup);
        view.addSubview(&alias);
        view.addSubview(&text_replies);

        let a = NSAlert::new(mtm);
        a.setAlertStyle(NSAlertStyle::Critical);
        a.setMessageText(&NSString::from_str("Grant a Codex conversation"));
        a.setInformativeText(&NSString::from_str(GRANT_WARNING));
        a.addButtonWithTitle(&NSString::from_str("Grant"));
        a.addButtonWithTitle(&NSString::from_str("Cancel"));
        a.setAccessoryView(Some(&view));
        if self.run_modal(&a) != FIRST_BUTTON {
            return;
        }
        let idx = popup.indexOfSelectedItem();
        let Some(conv) = usize::try_from(idx).ok().and_then(|i| list.get(i)) else {
            return;
        };
        let typed = alias.stringValue().to_string().trim().to_owned();
        let alias_name = if typed.is_empty() {
            desktop::suggest_alias(&conv.project)
        } else {
            typed
        };
        let r = self.core().desktop.add_grant(
            &alias_name,
            &conv.id,
            &conv.cwd,
            text_replies.state() == STATE_ON,
        );
        match r {
            Ok(()) => {
                self.alert(
                    "Granted",
                    &format!("Use /ask {alias_name} TEXT or /use {alias_name} in WeChat after you start wx2gpt."),
                    false,
                );
            }
            Err(e) => {
                self.alert("Not granted", e, false);
            }
        }
        self.refresh_menu(true);
    }

    pub(super) fn revoke(&self, index: isize) {
        if self.worker_running() {
            self.alert(
                "Stop wx2gpt first",
                "Project grants can only change while wx2gpt is stopped.",
                false,
            );
            return;
        }
        let meta = self.meta();
        let Some(g) = usize::try_from(index)
            .ok()
            .and_then(|i| meta.active_grants().get(i).map(|g| g.alias.clone()))
        else {
            return;
        };
        if self.alert(
            "Revoke access?",
            &format!("WeChat will no longer reach the conversation granted as \"{g}\"."),
            true,
        ) {
            let r = self.core().desktop.revoke_grant(&g);
            self.report(r);
        }
        self.refresh_menu(true);
    }
}
