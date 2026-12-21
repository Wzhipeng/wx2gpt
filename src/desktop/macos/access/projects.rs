//! Discover, grant and revoke individual desktop conversations.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSAlert, NSButton, NSTextField, NSView};
use serde_json::Value;

use crate::codex::{self, Connection};
use crate::desktop;
use crate::gateway::config;
use crate::platform::{self, lock};
use crate::redaction;

use super::grant_options::{self, OptionFields};
use super::search::Entry;

use crate::desktop::macos::{ns, tr, window::rect, Controller, FIRST_BUTTON, STATE_ON};

const MAX_CONVERSATIONS: usize = 2000;
/// Revoke buttons and menu items for project grants use tags from here.
pub(in crate::desktop::macos) const PROJECT_TAG: isize = 1000;

#[derive(Clone)]
pub(in crate::desktop::macos) struct Conversation {
    id: String,
    cwd: String,
    label: String,
    project: String,
}

type InventoryResult = Result<Vec<Conversation>, &'static str>;

pub(in crate::desktop::macos) struct InventorySlot {
    profile: desktop::Profile,
    result: Arc<Mutex<Option<InventoryResult>>>,
}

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
                    .unwrap_or_else(|| tr("(untitled)").to_owned());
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
        let mut list = match result {
            Ok(list) => list,
            Err(e) => {
                self.alert("Could not load conversations", e, false);
                return;
            }
        };
        let grants = before.active_grants();
        list.retain(|c| !grants.iter().any(|g| g.thread_id == c.id));
        if list.is_empty() {
            self.alert("No conversations to add", "Open a local, non-archived conversation in Codex. Already granted conversations are hidden.", false);
            return;
        }
        self.grant_dialog(list, &before);
    }

    fn grant_dialog(&self, list: Vec<Conversation>, before: &desktop::Profile) {
        let mtm = self.mtm();
        let height = 166. + super::grant_options::ROW_HEIGHT;
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., 460., height));
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns("Add a Codex conversation"));
        alert.setInformativeText(&ns(
            "Choose one conversation. An alias starts with a lowercase letter and uses up to 16 lowercase letters, numbers, hyphens or underscores. By default WeChat receives status only."
        ));
        let review = alert.addButtonWithTitle(&ns("Review"));
        alert
            .addButtonWithTitle(&ns("Cancel"))
            .setKeyEquivalent(&ns("\u{1b}"));
        // Search the project and title. The full path is never shown here.
        let entries = list
            .iter()
            .map(|c| Entry {
                label: c.label.clone(),
                haystack: format!("{} {}", c.label, c.cwd),
            })
            .collect();
        let below = self.install_picker(
            &view,
            height,
            entries,
            "Search by project, conversation or folder",
            review,
        );
        let alias = alias_field(mtm, below - 26.);
        let text_replies = replies_checkbox(mtm, below - 58.);
        let options = OptionFields::new(mtm, below - 90.);
        view.addSubview(&alias);
        view.addSubview(&text_replies);
        options.add_to(&view);
        alert.setAccessoryView(Some(&view));
        let action = self.run_modal(&alert);
        let choice = self.take_picker_choice();
        if action != FIRST_BUTTON {
            return;
        }
        let Some(conv) = choice.and_then(|i| list.get(i)) else {
            return;
        };
        let typed = alias.stringValue().to_string().trim().to_owned();
        let name = if typed.is_empty() {
            before.available_alias(&conv.project)
        } else {
            typed
        };
        if !config::valid_alias(&name)
            || name == desktop::SAFE_ALIAS
            || before.active_grants().iter().any(|g| g.alias == name)
        {
            self.alert("Choose another alias", "Use a unique alias starting with a lowercase letter. Leave it empty for an automatic suggestion.", false);
            return;
        }
        let options = match options.read() {
            Ok(options) => options,
            Err(why) => {
                self.alert("Choose another nickname", why, false);
                return;
            }
        };
        let text = text_replies.state() == STATE_ON;
        let mode = if text {
            "Filtered text replies"
        } else {
            "Status only"
        };
        let folder = redaction::terminal_safe(&conv.cwd, 260);
        let mut description = format!("{}\n{}\n\n/use {name}  ·  {}", conv.label, folder, tr(mode));
        if let Some(summary) =
            grant_options::grant_note(options.label.as_deref(), options.expires_ms)
        {
            description.push_str(&format!("\n{summary}"));
        }
        description.push_str(&format!(
            "\n\n{}",
            tr("Messages from your WeChat account will run with this conversation’s full Codex permissions, including any tools and file writes. Status-only mode still runs the task.")
        ));
        self.change_access(before, "Grant this conversation?", &description, |store| {
            store.add_grant(&name, &conv.id, &conv.cwd, text, &options)
        });
    }

    /// Tags from `PROJECT_TAG` up address project grants. Tags are resolved
    /// through the aliases of the view the user clicked, never through the
    /// current list, so a stale view cannot revoke a different grant.
    pub(in crate::desktop::macos) fn revoke(&self, index: isize) {
        let rendered = self.ivars().rendered.borrow().clone();
        let alias = match index.checked_sub(PROJECT_TAG) {
            Some(i) => usize::try_from(i)
                .ok()
                .and_then(|i| rendered.1.get(i).cloned()),
            None => usize::try_from(index)
                .ok()
                .and_then(|i| rendered.0.get(i).cloned()),
        };
        let Some(alias) = alias else {
            return;
        };
        if index >= PROJECT_TAG {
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

/// The optional alias field shared by both grant dialogs.
pub(in crate::desktop::macos) fn alias_field(
    mtm: objc2::MainThreadMarker,
    y: f64,
) -> Retained<NSTextField> {
    let alias = NSTextField::new(mtm);
    alias.setFrame(rect(0., y, 460., 24.));
    alias.setPlaceholderString(Some(&ns("WeChat alias, e.g. web (optional)")));
    alias.setAccessibilityLabel(Some(&ns("WeChat alias, e.g. web (optional)")));
    alias
}

/// Off by default: WeChat receives status only.
pub(in crate::desktop::macos) fn replies_checkbox(
    mtm: objc2::MainThreadMarker,
    y: f64,
) -> Retained<NSButton> {
    let check = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &ns("Send filtered text replies to WeChat"),
            None,
            None,
            mtm,
        )
    };
    check.setFrame(rect(0., y, 460., 22.));
    check
}
