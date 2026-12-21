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
use super::picker::{Choice, Request, Reviewed, Terms};
use super::{impact, sheets};

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Answer, Intent, Sheet, Tone};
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
            self.inform(
                Tone::Info,
                say("All 16 chat grants are in use", "16 个会话授权已用完"),
                say(
                    "Remove a chat on the Conversations page to add another.",
                    "请先在「会话」页面移除一个会话，再添加新的。",
                ),
                say(
                    "Grants waiting for a review count too. Shared projects have their own limit.",
                    "待复核的授权也计算在内。共享项目有单独的上限。",
                ),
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
                if self
                    .codex_unreadable(say("Could not read Codex chats", "无法读取 Codex 会话"), e)
                {
                    match slot.wanted {
                        Wanted::Add => self.begin_grant(),
                        Wanted::Review(alias) => self.begin_review(&alias),
                    }
                }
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
            self.inform(
                Tone::Info,
                say("No chats to add", "没有可添加的会话"),
                say(
                    "Codex has no other local chat that accepts input",
                    "Codex 没有其他可接收输入的本地会话",
                ),
                say(
                    "Open a local chat in Codex, then retry. Shared chats are not listed.",
                    "请在 Codex 中打开本地会话后重试。已共享的不会列出。",
                ),
            );
            return;
        }
        self.grant_dialog(list, &before, &account, complete);
    }

    /// Codex could not be read; nothing was shown or changed. True when
    /// the user chose Try Again.
    pub(super) fn codex_unreadable(&self, title: &str, why: &str) -> bool {
        let sheet = Sheet::new(title)
            .callout(
                Tone::Warning,
                tr(why),
                say(
                    "Nothing changed. Check that Codex is installed and signed in.",
                    "未做更改。请确认已安装并登录 Codex。",
                ),
            )
            .safe(say("Close", "关闭"))
            .primary(say("Try Again", "重试"), Intent::Confirm);
        self.show(sheet) == Answer::Primary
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
            note: "Uses the chat’s own tools and write permissions.",
            choices,
        };
        let taken = before.taken_aliases();
        let waiting = |i: usize| {
            before
                .active_grants()
                .into_iter()
                .find(|g| g.thread_id == list[i].id && g.needs_review())
                .map(|g| g.alias.clone())
        };
        // `None` picks a grant waiting for a review: it is reviewed as it is.
        let picked = self.pick(request, |i, draft| {
            if waiting(i).is_some() {
                return Reviewed::Accept(None);
            }
            let terms = match Terms::read(draft, &before.available_alias(&list[i].project), &taken)
            {
                Ok(terms) => terms,
                Err(why) => return Reviewed::Refuse(why),
            };
            let c = &list[i];
            match self.review_sheet(sheets::grant_chat(
                &c.name,
                &c.id,
                &c.cwd,
                &terms,
                before.phone_english,
            )) {
                Answer::Primary => Reviewed::Accept(Some(terms)),
                _ => Reviewed::Back,
            }
        });
        let Some((index, terms)) = picked else {
            return;
        };
        let Some(terms) = terms else {
            if let Some(alias) = waiting(index) {
                self.review_dialog(before, &alias, &list[index..=index], account);
            }
            return;
        };
        let conv = &list[index];
        self.apply_access(before, |store| {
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
            self.access_changed();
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
            self.access_changed();
            return;
        };
        let impact = impact::chat_revoke(&before, &grant);
        let left = impact::remaining(&before, Some(&alias), None);
        self.change_access(
            &before,
            sheets::revoke_chat(&grant, &impact, &left),
            |store| store.revoke_grant(&alias),
        );
    }

    /// Shows a review sheet, with a reconnect note if the connection runs.
    pub(in crate::desktop::macos) fn review_sheet(&self, sheet: Sheet) -> Answer {
        let sheet = if self.worker_running() {
            sheet.note(sheets::reconnect_note())
        } else {
            sheet
        };
        self.show(sheet)
    }

    /// Reviews `sheet`; only its primary action applies `change`.
    pub(in crate::desktop::macos) fn change_access(
        &self,
        before: &desktop::Profile,
        sheet: Sheet,
        change: impl FnOnce(&desktop::ProfileStore) -> Result<(), &'static str>,
    ) {
        if self.review_sheet(sheet) == Answer::Primary {
            self.apply_access(before, change);
        }
    }

    // Leave the current worker untouched while searching or cancelling. Only
    // reconnect if it was running and its permissions still match the review.
    pub(in crate::desktop::macos) fn apply_access(
        &self,
        before: &desktop::Profile,
        change: impl FnOnce(&desktop::ProfileStore) -> Result<(), &'static str>,
    ) {
        let restart = self.worker_running();
        if !before.same_access(&self.meta())
            || (restart
                && self
                    .core()
                    .worker
                    .as_ref()
                    .is_some_and(|w| !before.same_access(&w.started_with)))
        {
            self.refresh_menu(true);
            self.access_changed();
            return;
        }
        if restart {
            self.stop_worker();
        }
        if !before.same_access(&self.meta()) {
            self.not_applied(
                say("Access changed meanwhile", "访问设置已变化"),
                changed_why(),
                restart,
            );
            return;
        }
        let result = change(&self.core().desktop);
        if let Err(e) = result {
            self.not_applied(
                say("Access not updated", "访问权限没有更新"),
                tr(e),
                restart,
            );
        } else {
            if restart {
                self.start_worker();
            }
            self.check_codex();
        }
        self.refresh_menu(true);
    }

    /// The settings changed since a review was shown; nothing was applied.
    pub(in crate::desktop::macos) fn access_changed(&self) {
        self.not_applied(
            say("Access changed meanwhile", "访问设置已变化"),
            changed_why(),
            false,
        );
    }

    /// Nothing was granted or removed. If the connection was stopped for
    /// the change, the sheet says so and offers Reconnect with the saved
    /// settings; the change itself is never retried.
    fn not_applied(&self, title: &str, why: &str, stopped: bool) {
        let sheet = Sheet::new(title).callout(
            Tone::Warning,
            why,
            say("Nothing was granted or removed.", "未授予或移除任何访问。"),
        );
        let sheet = if stopped {
            sheet
                .note(say(
                    "The connection is stopped. Reconnect uses the saved settings.",
                    "连接已停止，重新连接将使用已保存的设置。",
                ))
                .safe(say("Close", "关闭"))
                .primary(say("Reconnect", "重新连接"), Intent::Confirm)
        } else {
            sheet.primary(say("OK", "好"), Intent::Confirm)
        };
        if self.show(sheet) == Answer::Primary && stopped {
            self.start_worker();
        }
    }
}

fn changed_why() -> &'static str {
    say(
        "It changed while this was open. Review the list and try again.",
        "此窗口打开期间设置已变化，请查看列表后重试。",
    )
}
