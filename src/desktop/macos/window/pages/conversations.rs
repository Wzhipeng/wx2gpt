//! Conversations: the read-only safe chat, shared conversations and shared
//! projects. Each row names its kind in text, not only by icon or color.

use std::path::Path;

use objc2::sel;
use objc2_app_kit::{NSAccessibility, NSColor, NSView};

use super::super::controls::{caption, paragraph, rect, rule, text, tile};
use super::super::layout::{self, Layout, ROW};
use crate::desktop::macos::access::grant_options::{grant_note, phone_command};
use crate::desktop::macos::access::projects::PROJECT_TAG;
use crate::desktop::macos::app::readiness::Status;
use crate::desktop::macos::{ns, tr, Controller};
use crate::desktop::Profile;
use crate::redaction;

struct Row {
    icon: &'static str,
    tint: objc2::rc::Retained<NSColor>,
    title: String,
    detail: String,
    /// The phone-language command shown on the copy button.
    command: String,
    /// Revoke button tag; `None` for the safe chat.
    tag: Option<isize>,
}

fn reply_mode(allow_text_reply: bool) -> &'static str {
    if allow_text_reply {
        "Filtered replies"
    } else {
        "Status only"
    }
}

/// A shared conversation or project as it appears in a row.
struct Shared<'a> {
    alias: &'a str,
    label: Option<&'a str>,
    allow_text_reply: bool,
    expires_ms: Option<u64>,
}

impl Shared<'_> {
    /// Reply mode first: it stays readable when the row is narrow. The
    /// `/use` alias comes last, for typed shortcuts.
    fn detail(&self, place: &str) -> String {
        let mut parts = vec![
            tr(reply_mode(self.allow_text_reply)).to_owned(),
            place.to_owned(),
        ];
        parts.extend(grant_note(self.label, self.expires_ms));
        parts.push(format!("/use {}", self.alias));
        parts.join("  ·  ")
    }

    fn command(&self, phone_english: bool) -> String {
        phone_command(phone_english, self.label.unwrap_or(self.alias))
    }
}

fn status_hint(status: &str, ready: bool, check: Status, shared: bool) -> &'static str {
    match status {
        "Offline (retrying)" => "Check the network. wx2gpt will reconnect automatically.",
        "WeChat binding revoked" => "Your binding expired. Forget it in Settings, then pair again.",
        "Waiting for Keychain" => {
            "Check for a macOS prompt for wx2gpt. Enter your password only in the system dialog."
        }
        "Keychain unavailable" => {
            "Unlock your login keychain and retry. If the token was removed, pair again in Settings."
        }
        "Connection locked" => {
            "Quit any other gateway using this bot and check the desktop folder permissions."
        }
        "Folder unavailable" => {
            "Restore the original project folder, or revoke its conversation here before restarting."
        }
        "Settings changed elsewhere" => {
            "Access changed while connected, so wx2gpt stopped sending. Choose Start to reconnect with the saved settings."
        }
        "Stopped after an error" => {
            "Check Keychain, project folders and other bot connections. Then start again."
        }
        "Starting..." => "Waiting for WeChat. The first connection may take up to 45 seconds.",
        "Stopped" => "Choose Start, then send /menu in WeChat.",
        _ if !ready => check.guidance(),
        _ if !shared => "Send menu to ClawBot for the numbered menu, or /ask safe Reply OK to test.",
        _ => "Send menu in WeChat to choose a chat. Click a command to copy a shortcut.",
    }
}

impl Controller {
    pub(in crate::desktop::macos) fn conversations_page(
        &self,
        view: &NSView,
        l: &Layout,
        meta: &Profile,
        status: &str,
    ) {
        let core = self.core();
        let check = core.check.status;
        let ready = check == Status::Ready;
        let loading = core.inventory.is_some() || core.project_catalog.is_some();
        let grants = meta.active_grants();
        let project_grants = meta.active_project_grants();
        let shared = !grants.is_empty() || !project_grants.is_empty();
        let hint = if meta.dispatch_paused {
            tr("Paused from WeChat with 暂停. Nothing is forwarded until you resume here.")
        } else {
            tr(status_hint(status, ready, check, shared))
        };

        let mut rows = vec![Row {
            icon: "lock.shield.fill",
            tint: NSColor::systemMintColor(),
            title: tr("Safe chat").to_owned(),
            detail: tr("Read-only, no tools  ·  Default").to_owned(),
            command: if meta.phone_english { "exit" } else { "退出" }.to_owned(),
            tag: None,
        }];
        for (index, grant) in grants.iter().enumerate() {
            let folder = Path::new(&grant.cwd)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("/");
            let title = core
                .check
                .titles
                .get(&grant.thread_id)
                .unwrap_or(&grant.alias);
            let shared = Shared {
                alias: &grant.alias,
                label: grant.label.as_deref(),
                allow_text_reply: grant.allow_text_reply,
                expires_ms: grant.expires_ms,
            };
            rows.push(Row {
                icon: "text.bubble.fill",
                tint: NSColor::systemBlueColor(),
                title: title.clone(),
                detail: shared.detail(&redaction::terminal_safe(folder, 24)),
                command: shared.command(meta.phone_english),
                tag: Some(index as isize),
            });
        }
        for (index, grant) in project_grants.iter().enumerate() {
            let shared = Shared {
                alias: &grant.alias,
                label: grant.label.as_deref(),
                allow_text_reply: grant.allow_text_reply,
                expires_ms: grant.expires_ms,
            };
            rows.push(Row {
                icon: "square.stack.3d.up.fill",
                tint: NSColor::systemIndigoColor(),
                title: grant.name.clone(),
                detail: shared.detail(tr("Project, incl. future chats")),
                command: shared.command(meta.phone_english),
                tag: Some(PROJECT_TAG + index as isize),
            });
        }
        drop(core);

        let mut actions = Vec::new();
        if meta.dispatch_paused {
            actions.push(("Resume forwarding", sel!(resumeForwarding:), true, 150.));
        }
        let add_chat = actions.len();
        actions.push((
            if loading { "Loading…" } else { "Add Chat…" },
            sel!(grant:),
            ready && !loading,
            104.,
        ));
        if ready {
            actions.push(("Share Project…", sel!(grantProject:), !loading, 126.));
        } else if check != Status::Checking {
            actions.push(("Check again", sel!(checkCodex:), true, 112.));
        }
        let buttons = self.header(view, l, tr("Conversations"), hint, &actions);
        if ready && !loading && status == "Online" {
            buttons[add_chat].setKeyEquivalent(&ns("\r"));
        }

        let empty = if shared { 0. } else { 96. };
        let doc_h = ROW * rows.len() as f64 + empty;
        let (doc, width) = self.scroll_list(view, l.body, doc_h);
        let doc_h = doc.frame().size.height;
        let c = layout::columns(width);
        for (i, row) in rows.iter().enumerate() {
            let y = doc_h - ROW * (i + 1) as f64;
            if i > 0 {
                rule(&doc, rect(c.text_x, y + ROW, width - c.text_x - 14., 1.));
            }
            tile(&doc, row.icon, c.icon_x, y + 13., &row.tint);
            text(
                &doc,
                &row.title,
                rect(c.text_x, y + 31., c.text_w, 21.),
                14.,
                0.28,
            );
            caption(&doc, &row.detail, rect(c.text_x, y + 11., c.text_w, 18.));
            self.command(
                &doc,
                &row.command,
                rect(c.command_x, y + 15., c.command_w, 30.),
            );
            if let Some(tag) = row.tag {
                let revoke = self.button(
                    &doc,
                    "Revoke…",
                    sel!(removeGrant:),
                    rect(c.action_x, y + 15., c.action_w, 30.),
                    !loading,
                );
                revoke.setTag(tag);
                revoke.setAccessibilityLabel(Some(&objc2_foundation::NSString::from_str(
                    &format!("{} {}", tr("Revoke"), row.title),
                )));
            }
        }
        if !shared {
            let y = doc_h - ROW - empty;
            rule(&doc, rect(c.text_x, y + empty, width - c.text_x - 14., 1.));
            text(
                &doc,
                tr("No shared conversations yet"),
                rect(c.text_x, y + 58., width - c.text_x - 20., 22.),
                14.,
                0.25,
            );
            paragraph(
                &doc,
                tr("Use Add Chat to share one Codex chat. All other conversations stay private."),
                rect(c.text_x, y + 12., width - c.text_x - 20., 44.),
            );
        }
    }
}
