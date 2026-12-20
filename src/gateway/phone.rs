//! Phone navigation state: numbered menus, pending inputs and the selected
//! target. Everything lives in memory and is bound to stable IDs, never to
//! positions in a live list. A choice is only interpreted against the most
//! recent menu that WeChat confirmed as delivered and that has not expired.

use std::time::{Duration, Instant, SystemTime};

pub(super) const SELECTION_TTL: Duration = Duration::from_secs(15 * 60);
pub(super) const MENU_TTL: Duration = Duration::from_secs(5 * 60);
pub(super) const PAGE_SIZE: usize = 8;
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
        let age = now.wall.duration_since(self.wall).unwrap_or(ttl);
        ttl.saturating_sub(age).as_secs().div_ceil(60)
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
}

impl ProjectList {
    pub fn pages(&self) -> usize {
        self.threads.len().div_ceil(PAGE_SIZE).max(1)
    }

    /// Numbered items of the current page. Numbers continue across pages so a
    /// late reply to an earlier page can never pick a different conversation.
    pub fn page_items(&self) -> Vec<(usize, Item)> {
        self.threads
            .iter()
            .enumerate()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
            .map(|(i, t)| (i + 1, Item::Thread(t.clone())))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub(super) struct Menu {
    pub items: Vec<(usize, Item)>,
    pub list: Option<ProjectList>,
    pub stamp: Stamp,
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

#[derive(Default)]
pub(super) struct PhoneState {
    pub menu: Option<Menu>,
    pub form: Option<PendingForm>,
    pub selection: Option<(Target, Stamp)>,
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

    /// The unexpired selection. An expired one is cleared.
    pub fn selection(&mut self, now: Stamp) -> Option<Target> {
        match &self.selection {
            Some((target, since)) if since.fresh(SELECTION_TTL, now) => Some(target.clone()),
            Some(_) => {
                self.selection = None;
                None
            }
            None => None,
        }
    }

    /// Plain-text target: the selection, else the default route.
    pub fn plain_target(&mut self, default: Option<&str>, now: Stamp) -> Option<Target> {
        self.selection(now)
            .or_else(|| default.map(|d| Target::Route(d.to_owned())))
    }

    /// Continuous chat: each accepted message restarts the selection timer.
    pub fn touch(&mut self, target: &Target, now: Stamp) {
        if let Some((current, since)) = &mut self.selection {
            if current == target {
                *since = now;
            }
        }
    }

    pub fn select(&mut self, target: Target, now: Stamp) {
        self.selection = Some((target, now));
    }

    /// Consumes whatever input was pending. Expired or unacknowledged prompts
    /// swallow the text so it can never reach a write destination.
    pub fn take_form(&mut self, now: Stamp) -> FormInput {
        match self.form.take() {
            None => FormInput::None,
            Some(p) if p.delivered && p.stamp.fresh(MENU_TTL, now) => FormInput::Ready(p.form),
            Some(_) => FormInput::Stale,
        }
    }

    pub fn has_form(&self) -> bool {
        self.form.is_some()
    }

    /// Arms an input prompt after a reset. It accepts text only after
    /// `mark_delivered` with the returned epoch.
    pub fn offer_form(&mut self, form: Form, now: Stamp) -> u64 {
        self.reset();
        self.form = Some(PendingForm {
            form,
            stamp: now,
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
    ) -> u64 {
        self.form = None;
        self.loading = false;
        self.epoch += 1;
        self.menu = Some(Menu {
            items,
            list,
            stamp: now,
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
    ) -> Option<u64> {
        (self.epoch == epoch).then(|| self.offer_menu(items, list, now))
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
            .is_some_and(|m| m.delivered && m.stamp.fresh(MENU_TTL, now));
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
mod tests {
    use super::*;

    fn thread(n: usize) -> ThreadRef {
        ThreadRef {
            project: "web".into(),
            thread_id: format!("id-{n}"),
            title: format!("t{n}"),
        }
    }

    #[test]
    fn reserved_words_are_exact_whole_messages() {
        assert_eq!(word(" 菜单 "), Some(Word::Menu));
        assert_eq!(word("MENU"), Some(Word::Menu));
        assert_eq!(word("3"), Some(Word::Number(3)));
        assert_eq!(word("３"), Some(Word::Number(3)));
        assert_eq!(word("1234"), None);
        assert_eq!(word("菜单 一下"), None);
        assert_eq!(word("3 apples"), None);
        assert_eq!(word("新建"), Some(Word::New));
        assert_eq!(word("确认"), Some(Word::Confirm));
        assert_eq!(word("hello"), None);
    }

    #[test]
    fn choices_need_a_delivered_fresh_menu() {
        let now = Stamp::now();
        let mut s = PhoneState::default();
        assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
        let epoch = s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now);
        // Not yet acknowledged by WeChat.
        assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
        let epoch2 = s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now);
        s.mark_delivered(epoch);
        assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu), "stale epoch");
        s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now);
        s.mark_delivered(epoch2 + 1);
        assert_eq!(s.choose(2, now), Err(ChoiceError::NotListed));
        assert_eq!(s.choose(1, now), Ok(Item::Route("safe".into())));
        // Consumed: a repeated number fails closed.
        assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
    }

    #[test]
    fn menus_expire_and_clock_rollback_invalidates() {
        let now = Stamp::now();
        for later in [
            now.shifted(MENU_TTL, false),
            now.shifted(Duration::from_secs(1), true),
        ] {
            let mut s = PhoneState::default();
            let e = s.offer_menu(vec![(1, Item::Dot)], None, now);
            s.mark_delivered(e);
            assert_eq!(s.choose(1, later), Err(ChoiceError::NoMenu));
        }
    }

    #[test]
    fn paging_keeps_the_snapshot_and_numbers() {
        let list = ProjectList {
            project: "web".into(),
            threads: (0..10).map(thread).collect(),
            page: 0,
        };
        assert_eq!(list.pages(), 2);
        let first = list.page_items();
        assert_eq!(first.len(), PAGE_SIZE);
        assert_eq!(first[0], (1, Item::Thread(thread(0))));
        let second = ProjectList { page: 1, ..list }.page_items();
        assert_eq!(
            second,
            vec![(9, Item::Thread(thread(8))), (10, Item::Thread(thread(9)))]
        );
        let now = Stamp::now();
        let mut s = PhoneState::default();
        let e = s.offer_menu(second, None, now);
        s.mark_delivered(e);
        // A late reply for page one does not select from page two.
        assert_eq!(s.choose(3, now), Err(ChoiceError::NotListed));
    }

    #[test]
    fn selection_and_forms_expire() {
        let now = Stamp::now();
        let mut s = PhoneState::default();
        assert_eq!(
            s.plain_target(Some("safe"), now),
            Some(Target::Route("safe".into()))
        );
        s.select(Target::Thread(thread(1)), now);
        assert_eq!(
            s.plain_target(Some("safe"), now),
            Some(Target::Thread(thread(1)))
        );
        let later = now.shifted(SELECTION_TTL, false);
        assert_eq!(
            s.plain_target(Some("safe"), later),
            Some(Target::Route("safe".into()))
        );
        assert!(s.selection.is_none());
        s.select(Target::Thread(thread(1)), now);
        let back = now.shifted(Duration::from_secs(5), true);
        assert_eq!(s.plain_target(None, back), None);

        // Arming a prompt disarms the previous write destination.
        s.select(Target::Thread(thread(1)), now);
        let e = s.offer_form(Form::FirstPrompt("web".into()), now);
        assert!(s.selection.is_none());
        s.mark_delivered(e);
        assert_eq!(s.take_form(now.shifted(MENU_TTL, false)), FormInput::Stale);
        assert_eq!(s.take_form(now), FormInput::None);
        // An unacknowledged prompt swallows the text instead of forwarding it.
        s.offer_form(Form::Dot, now);
        assert_eq!(s.take_form(now), FormInput::Stale);
        let e = s.offer_form(Form::Dot, now);
        s.mark_delivered(e);
        assert_eq!(s.take_form(now), FormInput::Ready(Form::Dot));
        assert_eq!(s.take_form(now), FormInput::None);
    }

    #[test]
    fn loads_install_only_if_nothing_changed() {
        let now = Stamp::now();
        let mut s = PhoneState::default();
        s.select(Target::Thread(thread(1)), now);
        let e = s.begin_load();
        assert!(s.loading && s.selection.is_none());
        s.reset();
        assert!(s.offer_menu_if(e, vec![], None, now).is_none());
        assert!(!s.end_load(e));
        let e = s.begin_load();
        assert!(s.end_load(e));
        assert!(s.offer_menu_if(e, vec![], None, now).is_some());
        assert!(!s.loading);
    }

    #[test]
    fn touch_extends_only_the_same_target() {
        let now = Stamp::now();
        let mut s = PhoneState::default();
        s.select(Target::Thread(thread(1)), now);
        let later = now.shifted(SELECTION_TTL - Duration::from_secs(1), false);
        s.touch(&Target::Thread(thread(2)), later);
        s.touch(&Target::Thread(thread(1)), later);
        let after = now.shifted(SELECTION_TTL + Duration::from_secs(1), false);
        assert_eq!(s.selection(after), Some(Target::Thread(thread(1))));
    }
}
