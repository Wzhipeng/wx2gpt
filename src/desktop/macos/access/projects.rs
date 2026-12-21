//! Discover, grant and revoke individual desktop conversations.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use objc2::DefinedClass;
use serde_json::Value;

use crate::codex::projects::single_chat_ok;
use crate::codex::{self, Connection};
use crate::desktop;
use crate::gateway::config;
use crate::platform::{self, lock};
use crate::redaction;

use super::grant_options::id_tail;
use super::picker::{Choice, Request, Terms};

use crate::desktop::macos::{tr, Controller};

const MAX_CONVERSATIONS: usize = 2000;

#[derive(Clone)]
pub(in crate::desktop::macos) struct Conversation {
    pub(super) id: String,
    pub(super) cwd: String,
    pub(super) name: String,
    pub(super) project: String,
}

/// Chats read from Codex, with the account and workspace they belong to.
pub(super) struct Inventory {
    pub account: String,
    pub list: Vec<Conversation>,
    /// False if Codex did not list everything in time.
    pub complete: bool,
}

pub(super) type InventoryResult = Result<Inventory, &'static str>;

/// What a background read of Codex is for.
pub(super) enum Wanted {
    /// The Add chat picker.
    Add,
    /// Checking one grant saved before 0.9.1 before it is confirmed.
    Review(String),
}

pub(in crate::desktop::macos) struct InventorySlot {
    pub(super) profile: desktop::Profile,
    pub(super) wanted: Wanted,
    pub(super) result: Arc<Mutex<Option<InventoryResult>>>,
}

/// The salted Codex account and workspace, or why it is unknown.
pub(super) fn account(conn: &Connection) -> Result<String, &'static str> {
    match codex::projects::read_account_tag(conn) {
        Ok(Some(tag)) => Ok(tag),
        _ => Err("Could not confirm the Codex account and workspace."),
    }
}

/// Local single chats that accept input, newest first as Codex lists them.
fn load_conversations() -> InventoryResult {
    let conn = Connection::spawn(false).map_err(|_| "Codex is unavailable")?;
    let account = account(&conn)?;
    let mut out = Vec::new();
    let complete = codex::list_index(&conn, |t| {
        let id = t.get("id").and_then(Value::as_str);
        let cwd = t.get("cwd").and_then(Value::as_str);
        if let (Some(id), Some(cwd)) = (id, cwd) {
            if platform::canonical_uuid(id)
                && single_chat_ok(t)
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
                    .unwrap_or_else(|| tr("(untitled)").to_owned());
                let project = Path::new(cwd)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|s| redaction::terminal_safe(s, 40))
                    .unwrap_or_default();
                out.push(Conversation {
                    id: id.to_owned(),
                    cwd: cwd.to_owned(),
                    name,
                    project,
                });
            }
        }
        out.len() < MAX_CONVERSATIONS
    })
    .map_err(|_| "could not list Codex conversations")?;
    Ok(Inventory {
        account,
        list: out,
        complete,
    })
}

/// The picker entries. The second line shows the folder and the end of
/// the ID, so equal titles stay apart. A chat inside a shared project can
/// also be found by that project's name.
fn chat_choices(list: &[Conversation], profile: &desktop::Profile) -> Vec<Choice> {
    let shared = profile.active_project_grants();
    list.iter()
        .map(|c| {
            let mut context = format!("{}  ·  {}", c.project, id_tail(&c.id));
            if profile
                .active_grants()
                .iter()
                .any(|g| g.thread_id == c.id && g.needs_review())
            {
                context = format!("{}  ·  {context}", tr("Needs review"));
            }
            let mut haystack = format!("{} {} {}", c.name, c.project, c.cwd);
            for p in shared.iter().filter(|p| p.root == c.cwd) {
                context.push_str(&format!("  ·  {} {}", tr("In project"), p.name));
                haystack.push_str(&format!(" {}", p.name));
            }
            Choice {
                title: c.name.clone(),
                context,
                haystack,
                alias: profile.available_alias(&c.project),
            }
        })
        .collect()
}

impl Controller {
    pub(in crate::desktop::macos) fn begin_grant(&self) {
        let profile = self.meta();
        if profile.binding.is_none()
            || self.core().inventory.is_some()
            || self.ivars().in_modal.get()
        {
            return;
        }
        if profile.active_grants().len() >= desktop::MAX_GRANTS {
            self.alert(
                "Conversation limit reached",
                "Revoke one of the 16 conversations to add another.",
                false,
            );
            return;
        }
        let result = Arc::new(Mutex::new(None));
        self.core_mut().inventory = Some(InventorySlot {
            profile,
            wanted: Wanted::Add,
            result: result.clone(),
        });
        thread::spawn(move || {
            let list = load_conversations();
            *lock(&result) = Some(list);
        });
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn poll_inventory(&self) {
        let Some(result) = self
            .core()
            .inventory
            .as_ref()
            .and_then(|slot| lock(&slot.result).take())
        else {
            return;
        };
        let Some(slot) = self.core_mut().inventory.take() else {
            return;
        };
        self.refresh_menu(true);
        let before = slot.profile;
        if !before.same_access(&self.meta()) {
            return;
        }
        let Inventory {
            account,
            mut list,
            complete,
        } = match result {
            Ok(found) => found,
            Err(e) => {
                self.alert("Could not load conversations", e, false);
                return;
            }
        };
        if let Wanted::Review(alias) = slot.wanted {
            return self.review_dialog(&before, &alias, &list, &account);
        }
        // Granted chats are hidden, except ones waiting for a review:
        // picking one again reviews that grant.
        let grants = before.active_grants();
        list.retain(|c| {
            !grants
                .iter()
                .any(|g| g.thread_id == c.id && !g.needs_review())
        });
        if list.is_empty() {
            self.alert("No conversations to add", "Open a local, non-archived conversation in Codex. Already granted conversations are hidden.", false);
            return;
        }
        self.grant_dialog(list, &before, &account, complete);
    }

    fn grant_dialog(
        &self,
        list: Vec<Conversation>,
        before: &desktop::Profile,
        account: &str,
        complete: bool,
    ) {
        let choices = chat_choices(&list, before);
        let mut intro =
            tr("Choose one Codex chat. In WeChat, send 切到 and its nickname or alias.").to_owned();
        if !complete {
            intro.push(' ');
            intro.push_str(tr(
                "Codex did not list every chat in time; close and open this again to see the rest.",
            ));
        }
        let request = Request {
            title: "Add a chat",
            intro,
            search: "Search by chat, project or folder",
            note:
                "Keeps the chat’s own tools and write permissions. Status only still runs the task.",
            choices,
        };
        let taken = before.taken_aliases();
        let picked = self.pick(request, |i, draft| {
            Terms::read(draft, &before.available_alias(&list[i].project), &taken)
        });
        let Some((index, terms)) = picked else {
            return;
        };
        let conv = &list[index];
        if let Some(waiting) = before
            .active_grants()
            .into_iter()
            .find(|g| g.thread_id == conv.id && g.needs_review())
        {
            return self.review_dialog(before, &waiting.alias, &list[index..=index], account);
        }
        let description = format!(
            "{}  ({})\n{}\n\n{}\n\n{}",
            conv.name,
            id_tail(&conv.id),
            redaction::terminal_safe(&conv.cwd, 260),
            terms.summary(),
            tr("Messages from your WeChat account will run with this conversation’s full Codex permissions, including any tools and file writes. Status-only mode still runs the task.")
        );
        self.change_access(before, "Grant this conversation?", &description, |store| {
            store.add_grant(
                &terms.alias,
                &conv.id,
                &conv.cwd,
                terms.text_replies,
                &terms.options,
                account,
            )
        });
    }

    /// Revokes the grant behind a revoke button. The tag indexes the grants
    /// the last render showed, so a filtered or stale view can only ever
    /// name the grant its row displayed; one that is gone is reported.
    pub(in crate::desktop::macos) fn revoke(&self, tag: isize) {
        use crate::desktop::macos::window::{key_at, still_current};
        let key = key_at(&self.ivars().ui.borrow().grants, tag).cloned();
        let Some(key) = key else {
            return;
        };
        if !still_current(&self.meta(), &key) {
            self.refresh_menu(true);
            self.alert(
                "Access changed",
                "Review the current settings and try again.",
                false,
            );
            return;
        }
        let alias = key.alias;
        if key.kind == crate::desktop::macos::window::GrantKind::Project {
            self.revoke_project(&alias);
            return;
        }
        let before = self.meta();
        let Some(grant) = before
            .active_grants()
            .into_iter()
            .find(|g| g.alias == alias)
            .cloned()
        else {
            self.alert(
                "Access changed",
                "Review the current settings and try again.",
                false,
            );
            return;
        };
        let surviving: Vec<_> = before
            .active_project_grants()
            .into_iter()
            .filter(|p| p.root == grant.cwd)
            .collect();
        let mut details = format!("/use {alias}\n\n");
        if surviving.is_empty() {
            details.push_str(tr(
                "WeChat will lose access to this conversation. Tasks already submitted to Codex can still run.",
            ));
        } else {
            details.push_str(tr(
                "This removes only the individual grant. The conversation STAYS reachable through the shared project:",
            ));
            for p in &surviving {
                let mode = if p.allow_text_reply {
                    "Filtered replies"
                } else {
                    "Status only"
                };
                details.push_str(&format!(
                    "\n/use {}  ·  {}  ·  {}",
                    p.alias,
                    p.name,
                    tr(mode)
                ));
                if p.allow_text_reply && !grant.allow_text_reply {
                    details.push('\n');
                    details.push_str(tr(
                        "Warning: its replies change from status only to filtered text, because the project allows text replies. Revoke the project too to prevent this.",
                    ));
                }
            }
        }
        details.push_str(&remaining_access(&before, Some(&alias), None));
        self.change_access(&before, "Revoke access?", &details, |store| {
            store.revoke_grant(&alias)
        });
    }

    // Leave the current worker untouched while searching or cancelling. Only
    // reconnect if it was running and its permissions still match the review.
    pub(in crate::desktop::macos) fn change_access(
        &self,
        before: &desktop::Profile,
        title: &str,
        details: &str,
        change: impl FnOnce(&desktop::ProfileStore) -> Result<(), &'static str>,
    ) {
        let running = self.worker_running();
        let mut info = details.to_owned();
        if running {
            info.push_str("\n\n");
            info.push_str(tr(
                "Continuing reconnects WeChat, clears /use and may interrupt pending replies.",
            ));
        }
        if !self.alert(title, &info, true) {
            return;
        }
        let restart = running && self.worker_running();
        if !before.same_access(&self.meta())
            || (restart
                && self
                    .core()
                    .worker
                    .as_ref()
                    .is_some_and(|w| !before.same_access(&w.started_with)))
        {
            self.refresh_menu(true);
            self.alert(
                "Access changed",
                "Review the current settings and try again.",
                false,
            );
            return;
        }
        if restart {
            self.stop_worker();
        }
        if !before.same_access(&self.meta()) {
            self.alert(
                "Access changed",
                "Review the current settings before starting.",
                false,
            );
            return;
        }
        let result = change(&self.core().desktop);
        if let Err(e) = result {
            self.alert("Could not update access", e, false);
        } else {
            if restart {
                self.start_worker();
            }
            self.check_codex();
        }
        self.refresh_menu(true);
    }
}

/// Everything that stays reachable after removing one grant.
pub(in crate::desktop::macos) fn remaining_access(
    profile: &desktop::Profile,
    removed_grant: Option<&str>,
    removed_project: Option<&str>,
) -> String {
    let mut out = format!(
        "\n\n{}\n/use safe  ·  {}",
        tr("Remaining WeChat access:"),
        tr("Read-only, no tools")
    );
    for g in profile.active_grants() {
        if Some(g.alias.as_str()) != removed_grant {
            let mode = if g.allow_text_reply {
                "Filtered replies"
            } else {
                "Status only"
            };
            out.push_str(&format!("\n/use {}  ·  {}", g.alias, tr(mode)));
        }
    }
    for p in profile.active_project_grants() {
        if Some(p.alias.as_str()) != removed_project {
            let mode = if p.allow_text_reply {
                "Filtered replies"
            } else {
                "Status only"
            };
            out.push_str(&format!(
                "\n/use {}  ·  {} {}  ·  {}",
                p.alias,
                tr("project"),
                p.name,
                tr(mode)
            ));
        }
    }
    out
}
