//! Navigation state, free of I/O so it can be tested on its own.
//!
//! - At most one pending interaction: a numbered menu or a one-message
//!   form. It acts only after WeChat confirmed its delivery, within its
//!   timeout, and only for messages written after it was sent.
//! - Where plain text goes: the default route, a confirmed selection, or
//!   nowhere while paused. Any switch attempt pauses forwarding; nothing
//!   falls back to another destination on its own.
//! - The previous target, up to three recent ones, and a short hold after a
//!   late result from another conversation.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use super::numbering::Numbering;
use super::{Form, Item, Purpose, Stamp, Target, ThreadRef, Topic, MAX_SNAPSHOT};
use crate::gateway::intake::{Arrival, Boundary};

pub(in crate::gateway) const MAX_RECENTS: usize = 3;
/// Favorites kept in memory for this run.
pub(in crate::gateway) const MAX_PINS: usize = 5;
/// A short message this soon after a late result from another
/// conversation is held for an explicit choice.
pub(in crate::gateway) const HOLD_WINDOW: Duration = Duration::from_secs(90);
pub(in crate::gateway) const HOLD_MAX_CHARS: usize = 20;

/// Items behind a paged menu, fixed when it was loaded so paging never
/// renumbers or reshuffles. A project is listed in windows of about
/// `MAX_SNAPSHOT`; the titles are shared, so paging copies only a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Listing {
    Project {
        project: String,
        threads: Arc<[ThreadRef]>,
        /// Conversations listed in earlier windows.
        before: usize,
        older: Older,
    },
    Topics(Vec<Topic>),
}

/// What lies past a project window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Older {
    Nothing,
    /// "下一页" on the last page loads the next window from this cursor.
    Load(String),
    /// More exist, but the listing stops at `MAX_LISTED`; search by name.
    Capped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) struct Snapshot {
    pub listing: Listing,
    pub page: usize,
    pub page_size: usize,
}

impl Snapshot {
    pub fn len(&self) -> usize {
        match &self.listing {
            Listing::Project { threads, .. } => threads.len(),
            Listing::Topics(topics) => topics.len(),
        }
    }

    pub fn pages(&self) -> usize {
        self.len().div_ceil(self.page_size.max(1)).max(1)
    }

    pub fn has_next(&self) -> bool {
        self.page + 1 < self.pages()
    }

    /// On the last page of a window with another window after it: where
    /// that one starts, and how many come before it.
    pub fn next_window(&self) -> Option<(&str, usize)> {
        match &self.listing {
            Listing::Project {
                threads,
                before,
                older: Older::Load(cursor),
                ..
            } if !self.has_next() => Some((cursor, before + threads.len())),
            _ => None,
        }
    }

    /// The items on the current page.
    pub fn page_items(&self) -> Vec<Item> {
        let range = self.page * self.page_size..;
        match &self.listing {
            Listing::Project { threads, .. } => threads
                .get(range)
                .unwrap_or_default()
                .iter()
                .take(self.page_size)
                .map(|t| Item::Target(Target::Thread(t.clone())))
                .collect(),
            Listing::Topics(topics) => topics
                .get(range)
                .unwrap_or_default()
                .iter()
                .take(self.page_size)
                .map(|t| Item::Topic(t.clone()))
                .collect(),
        }
    }

    pub fn project(&self) -> Option<&str> {
        match &self.listing {
            Listing::Project { project, .. } => Some(project),
            Listing::Topics(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
struct Menu {
    purpose: Purpose,
    items: Vec<(usize, Item)>,
    snapshot: Option<Snapshot>,
}

#[derive(Debug, Clone)]
enum Waiting {
    Menu(Menu),
    Form(Form),
}

#[derive(Debug, Clone)]
struct Pending {
    waiting: Waiting,
    issued: Stamp,
    ttl: Duration,
    /// Set once WeChat confirmed the delivery.
    armed: Option<Boundary>,
    /// Access revision when it was issued.
    revision: u64,
}

impl Pending {
    fn read_only(&self) -> bool {
        matches!(&self.waiting, Waiting::Menu(m) if m.purpose.read_only())
    }

    /// Armed, unexpired, issued under the current access and written
    /// after it was sent.
    fn accepts(&self, a: Arrival, now: Stamp, revision: u64) -> Result<(), ChoiceError> {
        let armed = self.armed.ok_or(ChoiceError::Unconfirmed)?;
        if !self.issued.fresh(self.ttl, now) {
            return Err(ChoiceError::Expired);
        }
        if self.revision != revision {
            return Err(ChoiceError::Outdated);
        }
        if !armed.admits(a) {
            return Err(ChoiceError::Early);
        }
        Ok(())
    }

    /// A menu or prompt that shows or acts on this project or one of its
    /// conversations.
    fn mentions_project(&self, project: &str) -> bool {
        let in_project = |t: &Target| matches!(t, Target::Thread(r) if r.project == project);
        match &self.waiting {
            Waiting::Menu(m) => {
                m.snapshot.as_ref().and_then(Snapshot::project) == Some(project)
                    || m.items.iter().any(|(_, i)| match i {
                        Item::Project(p) => p == project,
                        Item::Target(t) => in_project(t),
                        _ => false,
                    })
            }
            Waiting::Form(f) => matches!(f, Form::Once(t) if in_project(t)),
        }
    }

    fn mentions_topic(&self) -> bool {
        match &self.waiting {
            Waiting::Menu(m) => {
                matches!(m.purpose, Purpose::DotInbox)
                    || m.items
                        .iter()
                        .any(|(_, i)| matches!(i, Item::Topic(_) | Item::Target(Target::Topic(_))))
            }
            Waiting::Form(f) => matches!(f, Form::Preview(_) | Form::Once(Target::Topic(_))),
        }
    }
}

/// The confirmed write destination. `key` is the stable identity of the
/// conversation behind it, so an alias and a project entry for the same
/// thread share one activity.
#[derive(Debug, Clone)]
pub(in crate::gateway) struct Selection {
    pub target: Target,
    pub key: String,
    /// Later of: selected, last accepted question, last finished result.
    since: Stamp,
    /// Idle timeout in force when selected or last refreshed.
    ttl: Duration,
    /// Plain text counts only if written after the confirmation was sent.
    armed: Boundary,
    /// A clock rollback was seen: never offered back from Codex activity.
    no_resume: bool,
}

/// What `取消` returns to after a paused switch.
#[derive(Debug, Clone)]
pub(in crate::gateway) enum Resume {
    Nothing,
    Default,
    Selection(Selection),
}

impl Resume {
    pub fn target(&self) -> Option<&Target> {
        match self {
            Resume::Selection(s) => Some(&s.target),
            _ => None,
        }
    }
}

impl Selection {
    /// Still within its idle time (or busy), on a clock that never went back.
    fn live(&self, now: Stamp, working: bool) -> bool {
        !self.no_resume
            && !self.since.rolled_back(now)
            && (working || self.since.fresh(self.ttl, now))
    }
}

/// Why plain text is held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Why {
    /// A switch was started and not finished or cancelled.
    Switching,
    /// The selection ended after its idle time.
    Ended,
    /// A switch was chosen but its confirmation was not delivered.
    Unconfirmed,
    /// The destination lost its grant.
    Revoked,
    /// A message arrived too late or too long and was not handled.
    Dropped,
}

#[derive(Debug, Clone)]
pub(in crate::gateway) struct Paused {
    pub why: Why,
    pub resume: Resume,
    /// The idle end, reported to the first plain message after it.
    ended: Option<Ended>,
}

#[derive(Debug, Clone)]
enum Forward {
    Default(Boundary),
    Selected(Selection),
    Paused(Paused),
}

/// An idle-ended selection, handed out once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) struct Ended {
    pub target: Target,
    pub key: String,
    /// The idle deadline in Unix seconds (`None` after a clock rollback).
    pub deadline: Option<u64>,
    pub ttl: Duration,
}

/// Where ordinary text would go now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Plain {
    Target(Target),
    Default,
    /// Written before the current destination was confirmed.
    Early,
    Paused(Why),
    /// The selection just ended while idle; nothing is sent.
    Ended(Ended),
}

/// What ordinary text meets in the pending interaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Input {
    /// Nothing pending (a read-only list is dismissed).
    None,
    /// An expired or unconfirmed prompt or menu: the text is dropped.
    Stale,
    /// Written before the pending prompt or menu was sent.
    Early,
    /// A menu waits for a number.
    Choosing,
    /// A Dot message is shown; it waits for "追问" or "返回".
    Preview,
    Form(Form),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum ChoiceError {
    NoMenu,
    Unconfirmed,
    Expired,
    Early,
    /// Access changed since the menu was sent.
    Outdated,
    NotListed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum PinError {
    NotPinnable,
    Already,
    Full,
}

/// How long the selection stays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Idle {
    /// A request is in progress; idle time is not counted.
    Working,
    /// Minutes left, and the limit the selection was saved with.
    Minutes(u64, u64),
}

/// Where plain text goes, for status lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Where {
    Default,
    Target(Target),
    Paused(Why),
}

/// What is pending, for status lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Waits {
    Choice,
    Text,
    List,
}

#[derive(Debug, Clone)]
struct Late {
    target: Target,
    armed: Boundary,
    stamp: Stamp,
}

#[derive(Debug)]
pub(in crate::gateway) struct PhoneState {
    pending: Option<Pending>,
    forward: Forward,
    previous: Option<Target>,
    recents: Vec<Target>,
    /// Favorites, in the order they were added. Never Dot messages.
    pins: Vec<Target>,
    late: Option<Late>,
    /// Conversations listed in this run, searchable by name.
    seen: Vec<ThreadRef>,
    /// The project listed or switched into last. Searching by name then
    /// also asks Codex for that project's older conversations.
    opened: Option<String>,
    /// Requests in progress per conversation key. Survives navigation.
    work: HashMap<String, u32>,
    numbers: Numbering,
    last_seen: Option<Stamp>,
    /// A list is being loaded. Ordinary text is refused meanwhile.
    pub loading: bool,
    /// Bumped by every change, so background work cannot install a menu or
    /// selection after the user moved on.
    pub epoch: u64,
}

impl Default for PhoneState {
    fn default() -> PhoneState {
        PhoneState {
            pending: None,
            forward: Forward::Default(Boundary::OPEN),
            previous: None,
            recents: Vec::new(),
            pins: Vec::new(),
            late: None,
            seen: Vec::new(),
            opened: None,
            work: HashMap::new(),
            numbers: Numbering::default(),
            last_seen: None,
            loading: false,
            epoch: 0,
        }
    }
}

impl PhoneState {
    /// A clock rollback forgets every target that could be resumed, and
    /// drops pending menus, forms and the late-result hold.
    pub fn observe_clock(&mut self, now: Stamp) {
        if self.last_seen.is_some_and(|last| last.rolled_back(now)) {
            self.previous = None;
            self.late = None;
            self.pending = None;
            self.loading = false;
            match &mut self.forward {
                Forward::Paused(p) => p.resume = Resume::Nothing,
                Forward::Selected(s) => s.no_resume = true,
                Forward::Default(_) => {}
            }
            self.bump();
        }
        self.last_seen = Some(now);
    }

    fn bump(&mut self) -> u64 {
        self.epoch += 1;
        self.epoch
    }

    // ---- where plain text goes ----

    fn working(&self, key: &str) -> bool {
        self.work.get(key).is_some_and(|n| *n > 0)
    }

    /// Ends an idle selection: forwarding pauses and the target becomes the
    /// previous one, unless the clock went back. Work in progress pauses
    /// idle time.
    fn expire(&mut self, now: Stamp) {
        let Forward::Selected(sel) = &mut self.forward else {
            return;
        };
        if sel.since.rolled_back(now) || now.unix_secs().is_none() {
            sel.no_resume = true;
        }
        let working = self.work.get(&sel.key).is_some_and(|n| *n > 0);
        if sel.live(now, working) {
            return;
        }
        let ended = Ended {
            deadline: (!sel.no_resume)
                .then(|| sel.since.unix_secs())
                .flatten()
                .map(|s| s + sel.ttl.as_secs()),
            target: sel.target.clone(),
            key: sel.key.clone(),
            ttl: sel.ttl,
        };
        if !sel.no_resume {
            self.previous = Some(ended.target.clone());
        }
        self.forward = Forward::Paused(Paused {
            why: Why::Ended,
            resume: Resume::Nothing,
            ended: Some(ended),
        });
    }

    /// Where plain text written at `a` goes. Never falls back on its own.
    pub fn plain(&mut self, a: Arrival, now: Stamp) -> Plain {
        self.expire(now);
        match &mut self.forward {
            Forward::Default(b) => {
                if b.admits(a) {
                    Plain::Default
                } else {
                    Plain::Early
                }
            }
            Forward::Selected(s) => {
                if s.armed.admits(a) {
                    Plain::Target(s.target.clone())
                } else {
                    Plain::Early
                }
            }
            Forward::Paused(p) => match p.ended.take() {
                Some(ended) => Plain::Ended(ended),
                None => Plain::Paused(p.why),
            },
        }
    }

    pub fn place(&mut self, now: Stamp) -> Where {
        self.expire(now);
        match &self.forward {
            Forward::Default(_) => Where::Default,
            Forward::Selected(s) => Where::Target(s.target.clone()),
            Forward::Paused(p) => Where::Paused(p.why),
        }
    }

    /// The live selection, if any.
    pub fn selection(&mut self, now: Stamp) -> Option<Target> {
        match self.place(now) {
            Where::Target(t) => Some(t),
            _ => None,
        }
    }

    /// The selection a switch would return to, live or suspended.
    pub fn current(&mut self, now: Stamp) -> Option<Target> {
        self.expire(now);
        match &self.forward {
            Forward::Selected(s) => Some(s.target.clone()),
            Forward::Paused(p) => p.resume.target().cloned(),
            Forward::Default(_) => None,
        }
    }

    /// What `取消` would return to, if forwarding is paused. A suspended
    /// selection whose idle time ran out meanwhile is not returned to.
    pub fn resume(&self, now: Stamp) -> Option<Resume> {
        let Forward::Paused(p) = &self.forward else {
            return None;
        };
        Some(match &p.resume {
            Resume::Selection(s) if !s.live(now, self.working(&s.key)) => Resume::Nothing,
            other => other.clone(),
        })
    }

    pub fn idle(&mut self, now: Stamp) -> Option<Idle> {
        self.expire(now);
        let Forward::Selected(sel) = &self.forward else {
            return None;
        };
        Some(if self.working(&sel.key) {
            Idle::Working
        } else {
            Idle::Minutes(
                sel.since.remaining_minutes(sel.ttl, now),
                sel.ttl.as_secs() / 60,
            )
        })
    }

    /// Holds plain text back. The current destination is kept for `取消`.
    pub fn pause(&mut self, why: Why, now: Stamp) {
        self.expire(now);
        self.late = None;
        let resume = match &self.forward {
            Forward::Default(_) => Resume::Default,
            Forward::Selected(s) => Resume::Selection(s.clone()),
            Forward::Paused(p) => p.resume.clone(),
        };
        self.forward = Forward::Paused(Paused {
            why,
            resume,
            ended: None,
        });
        self.bump();
    }

    /// Makes `target` the destination after its confirmation was delivered.
    pub fn activate(
        &mut self,
        target: Target,
        key: String,
        armed: Boundary,
        now: Stamp,
        idle: Duration,
    ) {
        if let Some(current) = self.current(now) {
            if current != target {
                self.previous = Some(current);
            }
        }
        if let Target::Thread(t) = &target {
            self.opened = Some(t.project.clone());
        }
        if !matches!(target, Target::Topic(_)) {
            self.recents.retain(|t| *t != target);
            self.recents.insert(0, target.clone());
            self.recents.truncate(MAX_RECENTS);
        }
        self.late = None;
        self.forward = Forward::Selected(Selection {
            target,
            key,
            since: now,
            ttl: idle,
            armed,
            no_resume: false,
        });
        self.bump();
    }

    /// Back to the default destination (`退出`): pending input and the
    /// previous-target shortcut are cleared.
    pub fn set_default(&mut self, armed: Boundary) {
        self.pending = None;
        self.previous = None;
        self.late = None;
        self.loading = false;
        self.forward = Forward::Default(armed);
        self.bump();
    }

    /// Restores what a cancelled switch suspended, after it was rechecked
    /// and the notice was delivered. The selection keeps its idle timer;
    /// if that ran out meanwhile, it ends instead.
    pub fn restore(&mut self, resume: Resume, armed: Boundary, now: Stamp) {
        match resume {
            Resume::Nothing => return,
            Resume::Default => self.forward = Forward::Default(armed),
            Resume::Selection(mut s) => {
                s.armed = armed;
                self.forward = Forward::Selected(s);
                self.expire(now);
            }
        }
        self.bump();
    }

    pub fn previous(&self) -> Option<Target> {
        self.previous.clone()
    }

    pub fn recents(&self) -> &[Target] {
        &self.recents
    }

    pub fn pins(&self) -> &[Target] {
        &self.pins
    }

    /// Keeps `target` among favorites. Dot messages are never pinned.
    pub fn pin(&mut self, target: Target) -> Result<(), PinError> {
        if matches!(target, Target::Topic(_)) {
            return Err(PinError::NotPinnable);
        }
        if self.pins.contains(&target) {
            return Err(PinError::Already);
        }
        if self.pins.len() >= MAX_PINS {
            return Err(PinError::Full);
        }
        self.pins.push(target);
        Ok(())
    }

    /// Removes `target` from favorites; false if it was not there.
    pub fn unpin(&mut self, target: &Target) -> bool {
        let before = self.pins.len();
        self.pins.retain(|t| t != target);
        self.pins.len() < before
    }

    /// Every place this state remembers: the current or suspended
    /// destination, previous, recents and favorites.
    pub fn remembered(&self) -> Vec<Target> {
        let current = match &self.forward {
            Forward::Selected(s) => Some(&s.target),
            Forward::Paused(p) => p.resume.target(),
            _ => None,
        };
        let mut all: Vec<Target> = Vec::new();
        let places = current
            .into_iter()
            .chain(self.previous.as_ref())
            .chain(&self.recents)
            .chain(&self.pins);
        for target in places {
            if !all.contains(target) {
                all.push(target.clone());
            }
        }
        all
    }

    /// Forgets a target that lost its grant everywhere it is remembered.
    pub fn forget(&mut self, target: &Target, now: Stamp) {
        self.recents.retain(|t| t != target);
        self.pins.retain(|t| t != target);
        if self.previous.as_ref() == Some(target) {
            self.previous = None;
        }
        let selected = matches!(&self.forward, Forward::Selected(s) if s.target == *target);
        let suspended =
            matches!(&self.forward, Forward::Paused(p) if p.resume.target() == Some(target));
        if selected || suspended {
            self.pause(Why::Revoked, now);
            if let Forward::Paused(p) = &mut self.forward {
                p.resume = Resume::Nothing;
            }
        }
    }

    /// Forgets a project whose grant ended: its remembered conversations,
    /// any menu or prompt about it, and every place that points into it.
    pub fn forget_project(&mut self, project: &str, now: Stamp) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.mentions_project(project))
        {
            self.pending = None;
            self.bump();
        }
        let inside: Vec<Target> = self
            .remembered()
            .into_iter()
            .filter(|t| matches!(t, Target::Thread(r) if r.project == project))
            .collect();
        for target in &inside {
            self.forget(target, now);
        }
        self.seen.retain(|t| t.project != project);
        if self.opened.as_deref() == Some(project) {
            self.opened = None;
        }
    }

    /// Forgets every Dot excerpt held anywhere: the selection, the one
    /// suspended by a switch, previous, the late hold and pending lists.
    pub fn drop_topics(&mut self, now: Stamp) {
        let is_topic = |t: &Target| matches!(t, Target::Topic(_));
        if self.previous.as_ref().is_some_and(is_topic) {
            self.previous = None;
        }
        if self.late.as_ref().is_some_and(|l| is_topic(&l.target)) {
            self.late = None;
        }
        if self.pending.as_ref().is_some_and(Pending::mentions_topic) {
            self.pending = None;
            self.bump();
        }
        let selected = matches!(&self.forward, Forward::Selected(s) if is_topic(&s.target));
        let suspended =
            matches!(&self.forward, Forward::Paused(p) if p.resume.target().is_some_and(is_topic));
        if selected || suspended {
            self.pause(Why::Revoked, now);
            if let Forward::Paused(p) = &mut self.forward {
                p.resume = Resume::Nothing;
            }
        }
    }

    // ---- pending menus and forms ----

    /// Installs an unconfirmed menu with fresh numbers. `None` if too many
    /// numbers are still reserved by earlier menus.
    pub fn offer_menu(
        &mut self,
        purpose: Purpose,
        entries: Vec<Item>,
        snapshot: Option<Snapshot>,
        (now, ttl, revision): (Stamp, Duration, u64),
    ) -> Option<(u64, Vec<(usize, Item)>)> {
        let numbers = self.numbers.take(entries.len(), now, ttl)?;
        let items: Vec<(usize, Item)> = numbers.into_iter().zip(entries).collect();
        self.loading = false;
        self.pending = Some(Pending {
            waiting: Waiting::Menu(Menu {
                purpose,
                items: items.clone(),
                snapshot,
            }),
            issued: now,
            ttl,
            armed: None,
            revision,
        });
        Some((self.bump(), items))
    }

    /// Installs an unconfirmed one-message form.
    pub fn offer_form(&mut self, form: Form, (now, ttl, revision): (Stamp, Duration, u64)) -> u64 {
        self.loading = false;
        self.pending = Some(Pending {
            waiting: Waiting::Form(form),
            issued: now,
            ttl,
            armed: None,
            revision,
        });
        self.bump()
    }

    /// Activates what was offered under `epoch`, if nothing changed since.
    pub fn arm(&mut self, epoch: u64, armed: Boundary) -> bool {
        match &mut self.pending {
            Some(p) if self.epoch == epoch => {
                p.armed = Some(armed);
                true
            }
            _ => false,
        }
    }

    /// Drops whatever was pending. Returns whether something was.
    pub fn clear_pending(&mut self) -> bool {
        let had = self.pending.take().is_some() || self.loading;
        self.loading = false;
        self.bump();
        had
    }

    pub fn waits(&self) -> Option<Waits> {
        self.pending.as_ref().map(|p| match &p.waiting {
            Waiting::Menu(m) if m.purpose.read_only() => Waits::List,
            Waiting::Menu(_) => Waits::Choice,
            Waiting::Form(_) => Waits::Text,
        })
    }

    /// Ordinary text against the pending interaction.
    pub fn input(&mut self, a: Arrival, now: Stamp, revision: u64) -> Input {
        let Some(p) = &self.pending else {
            return Input::None;
        };
        if p.read_only() {
            self.clear_pending();
            return Input::None;
        }
        match p.accepts(a, now, revision) {
            Err(ChoiceError::Early) => return Input::Early,
            Err(_) => {
                self.clear_pending();
                return Input::Stale;
            }
            Ok(()) => {}
        }
        match &p.waiting {
            Waiting::Menu(_) => Input::Choosing,
            Waiting::Form(f) if !f.takes_text() => Input::Preview,
            Waiting::Form(f) => {
                let form = f.clone();
                self.clear_pending();
                Input::Form(form)
            }
        }
    }

    /// The purpose of the pending menu, if one is waiting.
    pub fn menu_purpose(&self) -> Option<&Purpose> {
        match &self.pending.as_ref()?.waiting {
            Waiting::Menu(m) => Some(&m.purpose),
            Waiting::Form(_) => None,
        }
    }

    /// Resolves a number against the pending menu. A switching menu is
    /// consumed; a read-only list stays for further numbers.
    pub fn choose(
        &mut self,
        n: usize,
        a: Arrival,
        now: Stamp,
        revision: u64,
    ) -> Result<(Purpose, Item), ChoiceError> {
        let p = self.pending.as_ref().ok_or(ChoiceError::NoMenu)?;
        let Waiting::Menu(menu) = &p.waiting else {
            return Err(ChoiceError::NoMenu);
        };
        if let Err(e) = p.accepts(a, now, revision) {
            if e != ChoiceError::Early {
                self.clear_pending();
            }
            return Err(e);
        }
        let item = menu
            .items
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, item)| item.clone())
            .ok_or(ChoiceError::NotListed)?;
        let purpose = menu.purpose.clone();
        if !purpose.read_only() {
            self.clear_pending();
        }
        Ok((purpose, item))
    }

    /// The paged list behind the pending menu, if it is live.
    pub fn snapshot(&self, a: Arrival, now: Stamp, revision: u64) -> Option<(Purpose, Snapshot)> {
        let p = self.pending.as_ref()?;
        let Waiting::Menu(menu) = &p.waiting else {
            return None;
        };
        p.accepts(a, now, revision).ok()?;
        Some((menu.purpose.clone(), menu.snapshot.clone()?))
    }

    /// The pending form, if it is live and `a` was written after it. It
    /// stays pending.
    pub fn form(&self, a: Arrival, now: Stamp, revision: u64) -> Option<Form> {
        let p = self.pending.as_ref()?;
        let Waiting::Form(form) = &p.waiting else {
            return None;
        };
        p.accepts(a, now, revision).ok()?;
        Some(form.clone())
    }

    /// Starts a background load: forwarding pauses and plain text is refused.
    pub fn begin_load(&mut self, now: Stamp) -> u64 {
        self.pause(Why::Switching, now);
        self.pending = None;
        self.loading = true;
        self.bump()
    }

    /// Ends a load. False if the user moved on meanwhile.
    pub fn end_load(&mut self, epoch: u64) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.loading = false;
        true
    }

    /// Remembers a project's conversations for search, newest listing wins.
    pub fn remember_threads(&mut self, project: &str, threads: &[ThreadRef]) {
        self.opened = Some(project.to_owned());
        self.seen.retain(|t| t.project != project);
        self.seen.extend(threads.iter().cloned());
        let excess = self.seen.len().saturating_sub(MAX_SNAPSHOT);
        self.seen.drain(..excess);
    }

    pub fn seen_threads(&self) -> &[ThreadRef] {
        &self.seen
    }

    /// The project listed or switched into last, if any.
    pub fn opened_project(&self) -> Option<&str> {
        self.opened.as_deref()
    }

    // ---- late results ----

    /// A result for `target` arrived while plain text goes elsewhere.
    pub fn note_late(&mut self, target: Target, armed: Boundary, now: Stamp) {
        self.late = Some(Late {
            target,
            armed,
            stamp: now,
        });
    }

    /// A short message right after a late result is held: returns the late
    /// conversation, so the user picks explicitly. Any message ends the hold.
    pub fn take_hold(&mut self, text: &str, a: Arrival, now: Stamp) -> Option<Target> {
        let late = self.late.take()?;
        (late.stamp.fresh(HOLD_WINDOW, now)
            && late.armed.admits(a)
            && text.chars().count() <= HOLD_MAX_CHARS)
            .then_some(late.target)
    }

    // ---- work in progress ----

    /// A question for `key` is being handled; idle time stops counting.
    pub fn begin_work(&mut self, key: &str, now: Stamp) {
        self.expire(now);
        *self.work.entry(key.to_owned()).or_insert(0) += 1;
    }

    /// The request is over. If it was accepted, its end starts a full idle
    /// period for that conversation only, whether it is selected or
    /// suspended by a switch in progress.
    pub fn end_work(&mut self, key: &str, now: Stamp, idle: Duration, accepted: bool) {
        self.expire(now);
        if let Some(n) = self.work.get_mut(key) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                self.work.remove(key);
            }
        }
        let sel = match &mut self.forward {
            Forward::Selected(sel) => Some(sel),
            Forward::Paused(Paused {
                resume: Resume::Selection(sel),
                ..
            }) => Some(sel),
            _ => None,
        };
        if let Some(sel) = sel.filter(|s| accepted && s.key == key && !s.no_resume) {
            sel.since = now;
            sel.ttl = idle;
        }
    }

    /// Updates a conversation title wherever it is remembered.
    pub fn retitle(&mut self, thread_id: &str, title: &str) {
        let fix = |t: &mut Target| {
            if let Target::Thread(r) = t {
                if r.thread_id == thread_id {
                    r.title = title.to_owned();
                }
            }
        };
        if let Forward::Selected(s) = &mut self.forward {
            fix(&mut s.target);
        }
        self.recents.iter_mut().for_each(fix);
        if let Some(p) = &mut self.previous {
            fix(p);
        }
    }
}
