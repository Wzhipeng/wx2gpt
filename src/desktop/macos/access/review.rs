//! Grants saved before 0.9.1 were not tied to a Codex account. They stay
//! saved but unused until the owner confirms them once on the Mac: the chat
//! is checked again in Codex (the same standalone rules as Add chat), and
//! the review shows its saved nickname, reply mode and end unchanged.
//! Nothing is widened: confirming only records the current account.

use std::sync::{Arc, Mutex};
use std::thread;

use objc2::DefinedClass;
use serde_json::{json, Value};

use crate::codex::{self, Connection, CALL_TIMEOUT};
use crate::desktop;
use crate::platform::lock;
use crate::redaction;

use super::grant_options::{ends_note, id_tail};
use super::projects::{account, Conversation, Inventory, InventoryResult, InventorySlot, Wanted};
use crate::desktop::macos::{tr, Controller};

/// Reads one granted chat again: same id and folder, still a standalone
/// chat in this account's index, and the account it belongs to.
fn check_chat(thread_id: &str, cwd: &str) -> InventoryResult {
    let conn = Connection::spawn(false).map_err(|_| "Codex is unavailable")?;
    let account = account(&conn)?;
    let read = conn
        .call(
            "thread/read",
            json!({ "threadId": thread_id }),
            CALL_TIMEOUT,
        )
        .map_err(|_| "Could not read this chat in Codex.")?;
    let listed = codex::thread_in_index(&conn, thread_id, cwd)
        .map_err(|_| "Could not list Codex conversations.")?;
    if !codex::verify_existing(&read, thread_id, cwd) || !listed {
        return Ok(Inventory {
            account,
            list: Vec::new(),
            complete: true,
        });
    }
    let name = read
        .pointer("/thread/name")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| redaction::terminal_safe(s, 60))
        .unwrap_or_else(|| tr("(untitled)").to_owned());
    let project = std::path::Path::new(cwd)
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| redaction::terminal_safe(s, 40))
        .unwrap_or_default();
    Ok(Inventory {
        account,
        list: vec![Conversation {
            id: thread_id.to_owned(),
            cwd: cwd.to_owned(),
            name,
            project,
        }],
        complete: true,
    })
}

impl Controller {
    /// The "Review…" button of the row at `tag`, if the row is still what
    /// the owner sees.
    pub(in crate::desktop::macos) fn review(&self, tag: isize) {
        use crate::desktop::macos::window::{key_at, still_current};
        let key = key_at(&self.ivars().ui.borrow().grants, tag).cloned();
        let Some(key) = key else {
            return;
        };
        if !still_current(&self.meta(), &key) {
            self.refresh_menu(true);
            return;
        }
        self.begin_review(&key.alias);
    }

    /// "Review…" on a row waiting for review: checks that chat in Codex in
    /// the background, then shows the review.
    pub(in crate::desktop::macos) fn begin_review(&self, alias: &str) {
        let profile = self.meta();
        let Some(grant) = profile
            .active_grants()
            .into_iter()
            .find(|g| g.alias == alias && g.needs_review())
            .cloned()
        else {
            return;
        };
        if self.core().inventory.is_some() || self.ivars().in_modal.get() {
            return;
        }
        let result = Arc::new(Mutex::new(None));
        self.core_mut().inventory = Some(InventorySlot {
            profile,
            wanted: Wanted::Review(grant.alias.clone()),
            result: result.clone(),
        });
        thread::spawn(move || {
            let checked = check_chat(&grant.thread_id, &grant.cwd);
            *lock(&result) = Some(checked);
        });
        self.refresh_menu(true);
    }

    /// Confirms one grant that needs a review, if `found` lists its chat.
    pub(super) fn review_dialog(
        &self,
        before: &desktop::Profile,
        alias: &str,
        found: &[Conversation],
        account: &str,
    ) {
        let Some(grant) = before
            .active_grants()
            .into_iter()
            .find(|g| g.alias == alias && g.needs_review())
            .cloned()
        else {
            return;
        };
        let Some(chat) = found
            .iter()
            .find(|c| c.id == grant.thread_id && c.cwd == grant.cwd)
        else {
            self.alert(
                "This chat cannot be used",
                "Codex no longer lists it as a local chat that accepts input. Revoke the grant, or add the chat again once Codex lists it.",
                false,
            );
            return;
        };
        let mode = if grant.allow_text_reply {
            "Filtered text replies"
        } else {
            "Status only"
        };
        let lasts = ends_note(grant.expires_ms).unwrap_or_else(|| tr("Never expires").to_owned());
        let mut details = format!(
            "{}  ({})\n{}\n\n/use {}  ·  {}\n{} {lasts}",
            chat.name,
            id_tail(&chat.id),
            redaction::terminal_safe(&chat.cwd, 260),
            grant.alias,
            tr(mode),
            tr("Access lasts:"),
        );
        if let Some(label) = &grant.label {
            details.push_str(&format!("\n{} {label}", tr("Nickname")));
        }
        details.push_str("\n\n");
        details.push_str(tr("This grant was saved by an earlier version. Confirming ties it to the Codex account signed in now; its nickname, reply mode and end stay the same."));
        details.push_str("\n\n");
        details.push_str(tr("Messages from your WeChat account will run with this conversation’s full Codex permissions, including any tools and file writes. Status-only mode still runs the task."));
        self.change_access(before, "Use this chat again?", &details, |store| {
            store.confirm_grant(&grant, account)
        });
    }
}
