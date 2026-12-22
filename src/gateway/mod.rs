//! Foreground gateway: one long-poller thread, one dispatcher (main thread),
//! and per-request route workers so controls and new inputs stay responsive
//! while turns run.
//!
//! Delivery is at-most-once: each inbound message is durably claimed (with the
//! advanced cursor) before any side effect, and nothing is replayed or retried.

mod actions;

pub(crate) fn discard_incoming(state_dir: &std::path::Path) -> Result<(), &'static str> {
    actions::inbox::discard(state_dir)
}
mod approvals;
mod commands;
pub mod config;
pub(crate) mod copy;
mod dispatch;
mod dot_link;
mod forward;
mod health;
mod intake;
mod labels;
mod phone;
mod polling;
mod ports;
mod results;
mod routes;
mod runtime;
mod storage;
mod tasks;
#[cfg(test)]
mod tests;
pub mod timing;
mod wiring;

pub use copy::PhoneLanguage;
pub use ports::{Access, AccessView, GrantRef};
pub use runtime::{request_stop, resume_dispatch, run, run_setup};
pub use timing::Timing;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::codex::Connection;
use crate::dot::{self, Hub};
use crate::gateway::config::Route;
use crate::platform::local_time::LocalTime;
use crate::platform::{self, lock};
use crate::redaction;
use crate::wechat::{self, Delivery};

use copy::{Message, Outcome};
use intake::Intake;
use ports::{Outbox, Runner};

/// A granted Codex project (desktop only). Conversations are found and
/// rechecked at use; none are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRoute {
    pub alias: String,
    pub project_id: String,
    pub root: String,
    pub name: String,
    /// Optional short local nickname shown on the phone.
    pub label: Option<String>,
    pub allow_text_reply: bool,
    pub codex_account: String,
    /// The owner opted in to getting changes and delivered files back.
    pub deliver_results: bool,
}

impl ProjectRoute {
    fn grant(&self) -> GrantRef<'_> {
        GrantRef {
            results: false,
            alias: &self.alias,
            id: Some(&self.project_id),
            replies: self.allow_text_reply,
        }
    }
}

/// Everything a gateway run needs, independent of where it was loaded from.
pub struct GatewaySetup {
    pub routes: Vec<Route>,
    pub projects: Vec<ProjectRoute>,
    /// Conversations that must stay status only even inside a project that
    /// allows text: individual status-only grants, including ones that are
    /// not usable yet because they wait for a review on the Mac.
    pub status_only: Vec<String>,
    pub phone: PhoneLanguage,
    /// Conversation timing and menu preferences.
    pub timing: Timing,
    /// Opt-in Dot through MCP Events (desktop only).
    pub dot_events: Option<crate::dot::events::EventsSetup>,
    pub dot_enabled: bool,
    /// Opt-in: remember short excerpts of today's Dot messages in memory.
    pub dot_excerpts: bool,
    /// Opt-in local notifications (desktop only). The gate rechecks the
    /// saved opt-in and binding before each one.
    pub notify: Option<Arc<dyn crate::notify::Gate>>,
    /// Fresh access checks at dispatch and before each result.
    pub access: Arc<dyn Access>,
    /// Route for plain text when nothing is selected (desktop "safe" only).
    pub default_alias: Option<String>,
    /// Desktop default chat with tools: text written at or before this
    /// moment (Unix ms) is refused. 0 for none.
    pub default_since_ms: u64,
    /// Optional friendly name of this Mac, shown by the health check.
    pub mac_label: Option<String>,
    /// Forwarding was paused from the phone and not yet resumed on the Mac.
    pub dispatch_paused: bool,
    /// The default chat (Follow Codex) asks command approvals on the phone.
    pub phone_approvals: bool,
    /// Conversation IDs with a direct grant that does not return results,
    /// so a project grant never returns them either.
    pub results_off: Vec<String>,
    pub account: Arc<wechat::Account>,
    /// Private directory holding state.json (and dot.sock if enabled).
    pub state_dir: PathBuf,
}

#[derive(Clone)]
struct ManagedSession {
    connection: Arc<Connection>,
    thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveTurn {
    turn_id: String,
    code: String,
}

#[derive(Default)]
struct RouteRuntime {
    busy: bool,
    session: Option<ManagedSession>,
    active: Option<ActiveTurn>,
}

struct RouteSlot {
    config: Route,
    runtime: Mutex<RouteRuntime>,
}

/// Clears the busy flag and active turn however the worker ends.
struct BusyGuard(Arc<RouteSlot>);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        let mut runtime = lock(&self.0.runtime);
        runtime.busy = false;
        runtime.active = None;
    }
}

/// At most this many conversations may have a bridge request in flight.
const MAX_BUSY_THREADS: usize = 4;

struct Gateway {
    outbox: Arc<dyn Outbox>,
    access: Arc<dyn Access>,
    runner: Arc<dyn Runner>,
    intake: Arc<Intake>,
    routes: Vec<Arc<RouteSlot>>,
    projects: Vec<ProjectRoute>,
    status_only: HashSet<String>,
    /// Conversations with a direct grant that does not return results.
    results_off: HashSet<String>,
    /// Unambiguous phone names for routes and projects, by alias.
    names: labels::Names,
    lang: PhoneLanguage,
    dot: Option<Arc<Hub>>,
    events: Option<Arc<crate::dot::events::Service>>,
    /// Today's Dot excerpts, when opted in.
    topics: Option<Mutex<crate::dot::events::Excerpts>>,
    notify: Option<Arc<dyn crate::notify::Gate>>,
    children: Mutex<Vec<Weak<Connection>>>,
    default_alias: Option<String>,
    /// Plain text written before this moment is refused (desktop default
    /// chat with tools; 0 for none).
    default_since_ms: u64,
    mac_label: Option<String>,
    phone: Mutex<phone::PhoneState>,
    tasks: Mutex<tasks::TaskBook>,
    storage: Option<storage::Store>,
    inbox: Option<Arc<actions::inbox::Inbox>>,
    actions: Mutex<actions::Actions>,
    /// Paused from the phone; only the Mac resumes it.
    dispatch_paused: AtomicBool,
    /// A pause from the phone could not be saved: the run ends and nothing
    /// resumes it.
    pause_unsaved: AtomicBool,
    /// Conversation IDs with a pending bridge request, across every route kind.
    busy_threads: Mutex<HashSet<String>>,
    pending_jobs: Mutex<forward::queue::Queue>,
    /// One background menu load at a time.
    loading: AtomicBool,
    /// One results request (changes or delivered files) at a time.
    results_busy: AtomicBool,
    reviewing: AtomicBool,
    health_busy: AtomicBool,
    /// Command approvals of the default chat in Follow Codex may be
    /// answered from the phone (opted in on the Mac).
    phone_approvals: bool,
    /// The approval waiting for 同意/拒绝 CODE, at most one.
    approval: Mutex<Option<approvals::Pending>>,
    /// Access as saved when this run started. Any later change to the
    /// binding, grants or Dot consent stops all sends until a reconnect.
    access_revision: u64,
    /// The saved access no longer matches; the run is ending.
    stale: AtomicBool,
}

/// Releases a conversation's busy mark however the worker ends.
struct ThreadGuard<'a>(&'a Gateway, String);

impl ThreadGuard<'_> {
    /// Moves a reservation to its real key in one step, so a creation never
    /// needs a second slot after thread/start.
    fn rekey(&mut self, key: &str) -> bool {
        let mut busy = lock(&self.0.busy_threads);
        if busy.contains(key) {
            return false;
        }
        busy.remove(&self.1);
        busy.insert(key.to_owned());
        self.1 = key.to_owned();
        true
    }
}

impl Drop for ThreadGuard<'_> {
    fn drop(&mut self) {
        lock(&self.0.busy_threads).remove(&self.1);
    }
}

/// The local day and its midnight, for daily counts.
fn local_day() -> Option<i64> {
    LocalTime::now().map(|t| t.day)
}

fn now_secs() -> u64 {
    platform::now_ms() / 1000
}

/// One accepted question for a conversation key, and its task record.
/// Dropping it records the final state, which starts a full idle period for
/// that conversation only. A task that ends without an outcome is unknown.
struct WorkGuard {
    gateway: Arc<Gateway>,
    key: String,
    task: u64,
    label: String,
    accepted: AtomicBool,
    finished: AtomicBool,
}

impl WorkGuard {
    fn begin(
        gateway: &Arc<Gateway>,
        target: &phone::Target,
        label: String,
        via: tasks::Via,
    ) -> WorkGuard {
        let key = gateway.work_key(target);
        let task = lock(&gateway.tasks).begin(label.clone(), Some(target.clone()), via, now_secs());
        Self::start(gateway, &key, task, gateway.task_label(&label, via, task))
    }

    fn start(gateway: &Arc<Gateway>, key: &str, task: u64, label: String) -> WorkGuard {
        lock(&gateway.phone).begin_work(key, phone::Stamp::now());
        WorkGuard {
            gateway: gateway.clone(),
            key: key.to_owned(),
            task,
            label,
            accepted: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        }
    }

    fn label(&self) -> &str {
        &self.label
    }

    fn delivery(&self, delivery: wechat::Delivery) {
        lock(&self.gateway.tasks).set_delivery(self.task, delivery == wechat::Delivery::Confirmed);
    }

    /// The question reached Codex (or may have: an unacknowledged submit
    /// counts too). Only then does its end start a new idle period.
    fn accept(&self) {
        self.accepted.store(true, Ordering::SeqCst);
    }

    /// Queued or running, as proven by Codex.
    fn progress(&self, state: tasks::State) {
        lock(&self.gateway.tasks).set(self.task, state, now_secs(), local_day());
    }

    /// Controls for a running managed turn, shown in the task's detail.
    fn control(&self, control: Option<tasks::Control>) {
        lock(&self.gateway.tasks).set_control(self.task, control);
    }

    /// The request was queued as this Codex message.
    fn sent(&self, thread_id: &str, client_id: &str) {
        lock(&self.gateway.tasks).set_sent(
            self.task,
            tasks::Sent {
                thread_id: thread_id.to_owned(),
                client_id: client_id.to_owned(),
            },
        );
    }

    fn finish(&self, outcome: &Outcome) {
        self.finished.store(true, Ordering::SeqCst);
        let state = tasks::State::of(outcome);
        lock(&self.gateway.tasks).set(self.task, state, now_secs(), local_day());
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        if !self.finished.load(Ordering::SeqCst) {
            self.finish(&Outcome::Unknown(copy::Unknown::Stopping));
        }
        let idle = self.gateway.timing().idle();
        let accepted = self.accepted.load(Ordering::SeqCst);
        lock(&self.gateway.phone).end_work(&self.key, phone::Stamp::now(), idle, accepted);
    }
}

impl dot::Sink for Gateway {
    fn deliver(&self, context: &str, text: &str) -> Delivery {
        self.deliver_dot_reply(context, text)
    }
}

impl Gateway {
    /// Sends one reply to the originating context, filtered again as a whole
    /// (model and Dot text are also filtered before being wrapped). Never retried.
    fn reply(&self, context: &str, text: &str) -> Delivery {
        if runtime::stopping() || !self.access_current() {
            return Delivery::Failed;
        }
        let body = redaction::reply(text);
        if context.trim().is_empty() {
            return Delivery::Failed;
        }
        let d = self.outbox.send(context, &body);
        println!("REPLY_{}", d.label().to_ascii_uppercase());
        d
    }

    fn send(&self, context: &str, message: &Message) -> Delivery {
        self.reply(context, &message.render())
    }

    /// Sends text that later input must come after. Returns the boundary
    /// only once WeChat confirms delivery.
    fn reply_marked(&self, context: &str, text: &str) -> Option<intake::Boundary> {
        let sent_ms = platform::now_ms();
        (self.reply(context, text) == Delivery::Confirmed).then(|| self.intake.after(sent_ms))
    }

    fn send_marked(&self, context: &str, message: &Message) -> Option<intake::Boundary> {
        self.reply_marked(context, &message.render())
    }

    fn say(&self, context: &str, message: &Message) {
        let _ = self.send(context, message);
    }

    /// The route a typed alias names. Internal routes (the default chat)
    /// have no typeable alias, so no command can name them directly.
    fn typed_slot(&self, alias: &str) -> Option<Arc<RouteSlot>> {
        self.slot(alias).filter(|_| config::valid_alias(alias))
    }

    fn slot(&self, alias: &str) -> Option<Arc<RouteSlot>> {
        self.routes
            .iter()
            .find(|s| s.config.alias == alias)
            .cloned()
    }

    fn track(&self, connection: &Arc<Connection>) {
        let mut c = lock(&self.children);
        c.retain(|w| w.strong_count() > 0);
        c.push(Arc::downgrade(connection));
    }

    fn kill_children(&self) {
        for connection in lock(&self.children).iter().filter_map(Weak::upgrade) {
            connection.kill();
        }
    }

    fn t<'a>(&self, zh: &'a str, en: &'a str) -> &'a str {
        self.lang.pick(zh, en)
    }

    /// A word to send, quoted for the phone language: 「切换」.
    fn q(&self, word: &str) -> String {
        self.lang.quote(word)
    }

    /// Current preferences; a saved change applies from the next use.
    fn timing(&self) -> Timing {
        timing::current()
    }

    /// Stable identity of the conversation behind a target: the thread ID
    /// for existing and project conversations, `route:ALIAS` otherwise.
    fn work_key(&self, target: &phone::Target) -> String {
        match target {
            phone::Target::Thread(t) => t.thread_id.clone(),
            phone::Target::Route(alias) => {
                match self.slot(alias).and_then(|s| s.config.thread_id.clone()) {
                    Some(thread) => thread,
                    None => format!("route:{alias}"),
                }
            }
            phone::Target::Topic(_) => "dot".to_owned(),
        }
    }

    fn project(&self, alias: &str) -> Option<&ProjectRoute> {
        self.projects.iter().find(|p| p.alias == alias)
    }

    /// Whether the target is still configured and its grant is still valid
    /// in the saved settings, checked fresh. Dot topics need Dot and the
    /// same binding.
    fn still_granted(&self, target: &phone::Target) -> bool {
        self.granted_in(&*self.access.view(), target)
    }

    /// `still_granted` against one read of the settings, for lists.
    fn granted_in(&self, view: &dyn AccessView, target: &phone::Target) -> bool {
        match target {
            phone::Target::Route(alias) => self
                .slot(alias)
                .is_some_and(|s| view.granted(s.config.grant())),
            phone::Target::Thread(t) => self.project_granted_in(view, &t.project),
            phone::Target::Topic(_) => {
                self.events.is_some() && self.topics.is_some() && self.access.bound()
            }
        }
    }

    /// Forgets every remembered place whose grant has ended since, so status,
    /// menus, back and cancel only ever offer places that still work.
    fn forget_ended_grants(&self) {
        let remembered = lock(&self.phone).remembered();
        let view = self.access.view();
        let ended: Vec<_> = remembered
            .into_iter()
            .filter(|t| !self.granted_in(&*view, t))
            .collect();
        if ended.is_empty() {
            return;
        }
        let mut phone = lock(&self.phone);
        for target in &ended {
            phone.forget(target, phone::Stamp::now());
        }
    }

    fn project_granted(&self, alias: &str) -> bool {
        self.project_granted_in(&*self.access.view(), alias)
    }

    fn project_granted_in(&self, view: &dyn AccessView, alias: &str) -> bool {
        self.project(alias).is_some_and(|p| view.granted(p.grant()))
    }

    /// The last check before each write to Codex, after every blocking read:
    /// still running; the same binding and saved access revision as at the
    /// start (so a different grant removed meanwhile also stops it); not
    /// paused in memory or in the saved settings; and this grant unchanged.
    fn write_gate(&self, grant: GrantRef<'_>) -> Result<(), copy::NotSent> {
        if runtime::stopping() {
            Err(copy::NotSent::Stopping)
        } else if !self.access_current() {
            Err(copy::NotSent::Revoked)
        } else if self.dispatch_paused() || self.access.paused() {
            Err(copy::NotSent::Paused)
        } else if !self.access.granted(grant) {
            Err(copy::NotSent::Revoked)
        } else {
            Ok(())
        }
    }

    /// Marks a conversation busy. Refuses duplicates and enforces the cap.
    fn claim_thread(&self, thread_id: &str) -> Result<ThreadGuard<'_>, copy::NotSent> {
        let mut busy = lock(&self.busy_threads);
        if busy.contains(thread_id) {
            return Err(copy::NotSent::Busy);
        }
        if busy.len() >= MAX_BUSY_THREADS {
            return Err(copy::NotSent::TooMany);
        }
        busy.insert(thread_id.to_owned());
        Ok(ThreadGuard(self, thread_id.to_owned()))
    }

    /// The saved binding and access still match this run. Once they do not,
    /// nothing more is sent or handled; the Mac reconnects with the new
    /// settings.
    fn access_current(&self) -> bool {
        if self.stale.load(Ordering::SeqCst) {
            return false;
        }
        let current = self.access.bound() && self.access.revision() == self.access_revision;
        if !current {
            self.stale.store(true, Ordering::SeqCst);
        }
        current
    }

    /// A pause found in the saved settings also holds here, whoever saved
    /// it. A saved resume never unpauses by itself; only `resume_dispatch`.
    fn follow_saved_pause(&self) {
        if self.access.paused() && !self.dispatch_paused.swap(true, Ordering::SeqCst) {
            println!("PHONE paused");
        }
    }

    /// A pause from the phone that could not be saved; the run must end.
    fn pause_unsaved(&self) -> bool {
        self.pause_unsaved.load(Ordering::SeqCst)
    }

    /// Forwarding was paused from the phone.
    fn dispatch_paused(&self) -> bool {
        self.dispatch_paused.load(Ordering::SeqCst)
    }

    /// Answer text if it may be shown; otherwise why not.
    fn finished(&self, reply: copy::Reply, answer: String) -> Outcome {
        match reply {
            copy::Reply::Text => Outcome::Answer(answer),
            copy::Reply::StatusOnly(why) => Outcome::Done(why),
            copy::Reply::Unverified => Outcome::Unverified,
        }
    }
}
