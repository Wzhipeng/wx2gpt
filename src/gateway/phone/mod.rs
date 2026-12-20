//! Phone navigation state: numbered menus, pending inputs and the selected
//! target. Everything lives in memory and is bound to stable IDs, never to
//! positions in a live list. A choice is only interpreted against the most
//! recent menu that WeChat confirmed as delivered and that has not expired.

use std::collections::HashMap;
use std::time::{Duration, Instant, SystemTime};

use super::timing::Timing;

mod menu;
pub(super) use menu::LoadingGuard;

pub(super) const MAX_SNAPSHOT: usize = 200;

/// Interface language for phone replies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhoneLanguage {
    #[default]
    Chinese,
    English,
}

impl PhoneLanguage {
    pub(super) fn pick<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            PhoneLanguage::Chinese => zh,
            PhoneLanguage::English => en,
        }
    }
}

/// A conversation inside a granted project, identified by its UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ThreadRef {
    pub project: String,
    pub thread_id: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// A configured route: the safe chat or an individual grant.
    Route(String),
    Thread(ThreadRef),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Item {
    Route(String),
    Project(String),
    Dot,
    Thread(ThreadRef),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Form {
    /// The next text becomes the first message of a new conversation.
    FirstPrompt(String),
    /// The next text is the proposed title.
    Rename(ThreadRef),
    /// Waiting for an explicit confirmation word.
    ConfirmRename(ThreadRef, String),
    /// The next text goes to Dot.
    Dot,
}

/// Wall and monotonic time together. Sleep, expiry and clock rollback all
/// invalidate a stamp.
#[derive(Debug, Clone, Copy)]
pub(super) struct Stamp {
    wall: SystemTime,
    mono: Instant,
}

impl Stamp {
    pub fn now() -> Stamp {
        Stamp {
            wall: SystemTime::now(),
            mono: Instant::now(),
        }
    }

    pub fn fresh(&self, ttl: Duration, now: Stamp) -> bool {
        now.wall
            .duration_since(self.wall)
            .is_ok_and(|age| age < ttl)
            && now.mono.saturating_duration_since(self.mono) < ttl
    }

    pub fn remaining_minutes(&self, ttl: Duration, now: Stamp) -> u64 {
        let age = now
            .wall
            .duration_since(self.wall)
            .unwrap_or(ttl)
            .max(now.mono.saturating_duration_since(self.mono));
        ttl.saturating_sub(age).as_secs().div_ceil(60)
    }

    /// Wall-clock seconds since the Unix epoch, if the clock is sane.
    pub fn unix_secs(&self) -> Option<u64> {
        self.wall
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }

    /// This moment, `secs` earlier.
    pub fn ago(&self, secs: u64) -> Stamp {
        let by = Duration::from_secs(secs);
        Stamp {
            wall: self.wall.checked_sub(by).unwrap_or(self.wall),
            mono: self.mono.checked_sub(by).unwrap_or(self.mono),
        }
    }

    /// The clock went backwards since this stamp.
    pub fn rolled_back(&self, now: Stamp) -> bool {
        now.wall.duration_since(self.wall).is_err()
    }

    #[cfg(test)]
    pub fn shifted(&self, by: Duration, back: bool) -> Stamp {
        if back {
            Stamp {
                wall: self.wall - by,
                mono: self.mono,
            }
        } else {
            Stamp {
                wall: self.wall + by,
                mono: self.mono + by,
            }
        }
    }
}

/// A snapshot of one project's conversations, paged without reloading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProjectList {
    pub project: String,
    pub threads: Vec<ThreadRef>,
    pub page: usize,
    /// Fixed when the list was loaded, so paging never renumbers.
    pub page_size: usize,
}

impl ProjectList {
    pub fn pages(&self) -> usize {
        self.threads.len().div_ceil(self.page_size).max(1)
    }

    /// Numbered items of the current page. Numbers continue across pages so a
    /// late reply to an earlier page can never pick a different conversation.
    pub fn page_items(&self) -> Vec<(usize, Item)> {
        self.threads
            .iter()
            .enumerate()
            .skip(self.page * self.page_size)
            .take(self.page_size)
            .map(|(i, t)| (i + 1, Item::Thread(t.clone())))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(super) struct Menu {
    pub items: Vec<(usize, Item)>,
    pub list: Option<ProjectList>,
    pub stamp: Stamp,
    /// The menu timeout in force when it was sent.
    pub ttl: Duration,
    pub delivered: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ChoiceError {
    /// No delivered menu, an expired one, or a number not on the current page.
    NoMenu,
    NotListed,
}

#[derive(Debug, Clone)]
pub(super) struct PendingForm {
    form: Form,
    stamp: Stamp,
    ttl: Duration,
    delivered: bool,
}

/// What ordinary text meets when it arrives.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum FormInput {
    None,
    /// An expired or unacknowledged prompt: the text is consumed, not forwarded.
    Stale,
    Ready(Form),
}

/// The selected write destination. `key` is the stable identity of the
/// conversation behind it (the thread ID, or `route:ALIAS` for a managed chat),
/// so an alias and a project entry for the same thread share one activity.
#[derive(Debug, Clone)]
pub(super) struct Selection {
    pub target: Target,
    pub key: String,
    /// Later of: selected, last accepted question, last finished result.
    since: Stamp,
    /// Idle timeout in force when the selection was made or last refreshed.
    ttl: Duration,
    /// Set the first time the selection is seen expired. Final: no later
    /// request, result or clock change revives it.
    ended: bool,
    /// Set when a clock rollback (or an unreadable clock) was ever seen.
    /// Final: the expired selection can then never be offered back from
    /// Codex activity, even after the clock catches up.
    no_resume: bool,
}

/// An idle-expired selection, as handed to the caller once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Ended {
    pub target: Target,
    pub key: String,
    /// The idle deadline in Unix seconds (`None` after a clock rollback).
    pub deadline: Option<u64>,
    pub ttl: Duration,
}

/// What ordinary text meets.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Plain {
    Target(Target),
    /// The selection ended while idle. It is cleared; nothing is sent.
    Expired(Ended),
    None,
}

/// How long the selection stays.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Idle {
    /// A request for this conversation is in progress; idle time is not counted.
    Working,
    /// Minutes left, and the idle limit this selection was saved with.
    Minutes(u64, u64),
    /// Ended while idle; the next plain message is refused once.
    Ended,
}

#[derive(Default)]
pub(super) struct PhoneState {
    pub menu: Option<Menu>,
    pub form: Option<PendingForm>,
    pub selection: Option<Selection>,
    /// Requests in progress per conversation key. Survives navigation, so a
    /// finished request is still counted correctly after the user moved on.
    work: HashMap<String, u32>,
    /// A list is being loaded. Ordinary text is refused meanwhile.
    pub loading: bool,
    /// Bumped by every invalidation, so background loads cannot install a
    /// menu or selection after the user moved on.
    pub epoch: u64,
}

impl PhoneState {
    /// Clears menus, pending inputs, loads and the selection. Every navigation
    /// step starts here, so no earlier write destination stays armed.
    pub fn reset(&mut self) {
        self.menu = None;
        self.form = None;
        self.selection = None;
        self.loading = false;
        self.epoch += 1;
    }

    /// Drops menus and prompts but keeps the selection (literal `/say` text).
    pub fn cancel_inputs(&mut self) {
        self.menu = None;
        self.form = None;
        self.epoch += 1;
    }

    /// Starts a background load and returns its epoch.
    pub fn begin_load(&mut self) -> u64 {
        self.reset();
        self.loading = true;
        self.epoch
    }

    /// Ends a load. Returns false if the user moved on meanwhile.
    pub fn end_load(&mut self, epoch: u64) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.loading = false;
        true
    }

    fn working(&self, key: &str) -> bool {
        self.work.get(key).is_some_and(|n| *n > 0)
    }

    /// Updates the sticky `ended` flag and returns whether the selection is
    /// live. Work in progress for the selected conversation pauses idle time.
    fn check(&mut self, now: Stamp) -> bool {
        let working = self
            .selection
            .as_ref()
            .is_some_and(|sel| self.working(&sel.key));
        let Some(sel) = &mut self.selection else {
            return false;
        };
        if sel.since.rolled_back(now) || now.unix_secs().is_none() {
            sel.no_resume = true;
        }
        if sel.ended || sel.no_resume || (!working && !sel.since.fresh(sel.ttl, now)) {
            sel.ended = true;
            return false;
        }
        true
    }

    /// The live selection. Seeing it expired ends it for good.
    pub fn selection(&mut self, now: Stamp) -> Option<Target> {
        self.check(now)
            .then(|| self.selection.as_ref().map(|s| s.target.clone()))
            .flatten()
    }

    /// Remaining idle time, or that the selection ended.
    pub fn idle(&mut self, now: Stamp) -> Option<Idle> {
        let live = self.check(now);
        let sel = self.selection.as_ref()?;
        Some(if !live {
            Idle::Ended
        } else if self.working(&sel.key) {
            Idle::Working
        } else {
            Idle::Minutes(
                sel.since.remaining_minutes(sel.ttl, now),
                sel.ttl.as_secs() / 60,
            )
        })
    }

    /// Plain-text target. An ended selection is cleared and reported once,
    /// so text is never silently sent somewhere else.
    pub fn plain(&mut self, default: Option<&str>, now: Stamp) -> Plain {
        if self.check(now) {
            if let Some(sel) = &self.selection {
                return Plain::Target(sel.target.clone());
            }
        }
        match self.selection.take() {
            Some(sel) => Plain::Expired(Ended {
                deadline: (!sel.no_resume)
                    .then(|| sel.since.unix_secs())
                    .flatten()
                    .map(|s| s + sel.ttl.as_secs()),
                target: sel.target,
                key: sel.key,
                ttl: sel.ttl,
            }),
            None => default.map_or(Plain::None, |d| Plain::Target(Target::Route(d.to_owned()))),
        }
    }

    /// Plain-text target, falling back to the default (labels).
    pub fn plain_target(&mut self, default: Option<&str>, now: Stamp) -> Option<Target> {
        self.selection(now)
            .or_else(|| default.map(|d| Target::Route(d.to_owned())))
    }

    pub fn select(&mut self, target: Target, key: String, now: Stamp, idle: Duration) {
        self.selection = Some(Selection {
            target,
            key,
            since: now,
            ttl: idle,
            ended: false,
            no_resume: false,
        });
    }

    /// A question for `key` is being handled. Idle time stops counting for a
    /// live selection of that conversation; an ended one stays ended.
    pub fn begin_work(&mut self, key: &str, now: Stamp) {
        self.check(now);
        *self.work.entry(key.to_owned()).or_insert(0) += 1;
    }

    /// The request is over. If it was accepted (`accepted`), its final state
    /// (answer, error, cancel or lost tracking) starts a full idle period
    /// with the current preference, for a live selection of that
    /// conversation only. A refused request changes nothing.
    pub fn end_work(&mut self, key: &str, now: Stamp, idle: Duration, accepted: bool) {
        let live = self.check(now);
        if let Some(n) = self.work.get_mut(key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.work.remove(key);
            }
        }
        if let Some(sel) = &mut self.selection {
            if live && accepted && sel.key == key {
                sel.since = now;
                sel.ttl = idle;
            }
        }
    }

    /// Consumes whatever input was pending. Expired or unacknowledged prompts
    /// swallow the text so it can never reach a write destination.
    pub fn take_form(&mut self, now: Stamp) -> FormInput {
        match self.form.take() {
            None => FormInput::None,
            Some(p) if p.delivered && p.stamp.fresh(p.ttl, now) => FormInput::Ready(p.form),
            Some(_) => FormInput::Stale,
        }
    }

    pub fn has_form(&self) -> bool {
        self.form.is_some()
    }

    /// Arms an input prompt after a reset. It accepts text only after
    /// `mark_delivered` with the returned epoch.
    pub fn offer_form(&mut self, form: Form, now: Stamp, timing: &Timing) -> u64 {
        let ttl = match form {
            Form::ConfirmRename(..) => timing.confirm(),
            _ => timing.menu(),
        };
        self.reset();
        self.form = Some(PendingForm {
            form,
            stamp: now,
            ttl,
            delivered: false,
        });
        self.epoch
    }

    /// Installs an undelivered menu. It is usable only after `mark_delivered`.
    pub fn offer_menu(
        &mut self,
        items: Vec<(usize, Item)>,
        list: Option<ProjectList>,
        now: Stamp,
        ttl: Duration,
    ) -> u64 {
        self.form = None;
        self.loading = false;
        self.epoch += 1;
        self.menu = Some(Menu {
            items,
            list,
            stamp: now,
            ttl,
            delivered: false,
        });
        self.epoch
    }

    /// Like `offer_menu`, atomically only if nothing changed since `epoch`.
    pub fn offer_menu_if(
        &mut self,
        epoch: u64,
        items: Vec<(usize, Item)>,
        list: Option<ProjectList>,
        now: Stamp,
        ttl: Duration,
    ) -> Option<u64> {
        (self.epoch == epoch).then(|| self.offer_menu(items, list, now, ttl))
    }

    /// Activates the menu or prompt sent under `epoch`, if still current.
    pub fn mark_delivered(&mut self, epoch: u64) {
        if self.epoch == epoch {
            if let Some(menu) = &mut self.menu {
                menu.delivered = true;
            }
            if let Some(form) = &mut self.form {
                form.delivered = true;
            }
        }
    }

    fn live_menu(&mut self, now: Stamp) -> Option<&Menu> {
        let ok = self
            .menu
            .as_ref()
            .is_some_and(|m| m.delivered && m.stamp.fresh(m.ttl, now));
        if !ok {
            self.menu = None;
        }
        self.menu.as_ref()
    }

    /// Resolves a number against the live menu and consumes the menu.
    pub fn choose(&mut self, n: usize, now: Stamp) -> Result<Item, ChoiceError> {
        let menu = self.live_menu(now).ok_or(ChoiceError::NoMenu)?;
        let item = menu
            .items
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, item)| item.clone())
            .ok_or(ChoiceError::NotListed)?;
        self.menu = None;
        self.epoch += 1;
        Ok(item)
    }

    /// The project list behind the live menu, if any.
    pub fn current_list(&mut self, now: Stamp) -> Option<ProjectList> {
        self.live_menu(now)?.list.clone()
    }
}

/// Reserved whole-message words. Everything else is ordinary text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Word {
    Menu,
    Next,
    Back,
    Exit,
    New,
    Rename,
    Status,
    Confirm,
    Number(usize),
}

fn number(text: &str) -> Option<usize> {
    let digits: String = text
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c,
        })
        .collect();
    (!digits.is_empty() && digits.len() <= 3 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

pub(super) fn word(text: &str) -> Option<Word> {
    let t = text.trim();
    let lower = t.to_ascii_lowercase();
    Some(match lower.as_str() {
        "菜单" | "menu" => Word::Menu,
        "下一页" | "下页" | "next" => Word::Next,
        "返回" | "back" => Word::Back,
        "退出" | "exit" => Word::Exit,
        "新建" | "new" => Word::New,
        "改名" | "重命名" | "rename" => Word::Rename,
        "状态" | "status" => Word::Status,
        "确认" | "confirm" => Word::Confirm,
        _ => Word::Number(number(t)?),
    })
}

#[cfg(test)]
mod tests;
