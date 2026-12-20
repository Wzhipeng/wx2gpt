//! Foreground gateway: one long-poller thread, one dispatcher (main thread),
//! and per-request route workers so controls and new inputs stay responsive
//! while turns run.
//!
//! Delivery is at-most-once: each inbound message is durably claimed (with the
//! advanced cursor) before any side effect, and nothing is replayed or retried.

mod commands;
pub mod config;
mod dispatch;
mod phone;
mod polling;
mod routes;
mod runtime;
#[cfg(test)]
mod tests;
pub mod timing;

pub use phone::PhoneLanguage;
pub use runtime::{request_stop, run, run_setup};
pub use timing::Timing;

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

use crate::codex::Connection;
use crate::dot::{self, Hub};
use crate::gateway::config::Route;
use crate::platform::lock;
use crate::redaction;
use crate::wechat::{self, Client, Delivery};

/// A granted Codex project (desktop only). Conversations are found and
/// rechecked at use; none are stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectRoute {
    pub alias: String,
    pub project_id: String,
    pub root: String,
    pub name: String,
    pub allow_text_reply: bool,
    pub codex_account: String,
}

/// Everything a gateway run needs, independent of where it was loaded from.
pub struct GatewaySetup {
    pub routes: Vec<Route>,
    pub projects: Vec<ProjectRoute>,
    pub phone: PhoneLanguage,
    /// Conversation timing and menu preferences.
    pub timing: Timing,
    /// Opt-in Dot through MCP Events (desktop only).
    pub dot_events: Option<crate::dot::events::EventsSetup>,
    pub dot_enabled: bool,
    /// Opt-in local notifications (desktop only). The gate rechecks the
    /// saved opt-in and binding before each one.
    pub notify: Option<std::sync::Arc<dyn crate::notify::Gate>>,
    /// Route for plain text when nothing is selected (desktop "safe" only).
    pub default_alias: Option<String>,
    pub account: wechat::Account,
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
    client: Client,
    routes: Vec<Arc<RouteSlot>>,
    projects: Vec<ProjectRoute>,
    lang: PhoneLanguage,
    dot: Option<Arc<Hub>>,
    events: Option<Arc<crate::dot::events::Service>>,
    children: Mutex<Vec<Weak<Connection>>>,
    default_alias: Option<String>,
    phone: Mutex<phone::PhoneState>,
    /// Conversation IDs with a pending bridge request, across every route kind.
    busy_threads: Mutex<HashSet<String>>,
    /// One background menu load at a time.
    loading: AtomicBool,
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

/// Marks one accepted question for a conversation key. Dropping it records
/// the final state (answer, error, cancel or lost tracking), which starts a
/// full idle period for that conversation only.
struct WorkGuard {
    gateway: Arc<Gateway>,
    key: String,
    accepted: AtomicBool,
}

impl WorkGuard {
    fn begin(gateway: &Arc<Gateway>, key: String) -> WorkGuard {
        lock(&gateway.phone).begin_work(&key, phone::Stamp::now());
        WorkGuard {
            gateway: gateway.clone(),
            key,
            accepted: AtomicBool::new(false),
        }
    }

    /// The question reached Codex (or may have: an unacknowledged submit
    /// counts too). Only then does its end start a new idle period.
    fn accept(&self) {
        self.accepted.store(true, Ordering::SeqCst);
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        let idle = self.gateway.timing().idle();
        let accepted = self.accepted.load(Ordering::SeqCst);
        lock(&self.gateway.phone).end_work(&self.key, phone::Stamp::now(), idle, accepted);
    }
}

impl dot::Sink for Gateway {
    fn deliver(&self, context: &str, text: &str) -> Delivery {
        self.reply(context, &format!("[dot] {}", redaction::reply(text)))
    }
}

impl Gateway {
    /// Sends one reply to the originating context, filtered again as a whole
    /// (model and Dot text are also filtered before being wrapped). Never retried.
    fn reply(&self, context: &str, text: &str) -> Delivery {
        if runtime::stopping() {
            return Delivery::Failed;
        }
        let d = self.client.send(context, &redaction::reply(text));
        println!("REPLY_{}", d.label().to_ascii_uppercase());
        d
    }

    fn say(&self, context: &str, text: &str) {
        let _ = self.reply(context, text);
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
        }
    }

    /// How long a selection lasts, in the current language.
    fn idle_line(&self) -> String {
        let m = self.timing().idle_minutes;
        match self.lang {
            PhoneLanguage::Chinese => format!(
                "空闲 {m} 分钟后结束（处理中不计）。/leave 或 退出 返回安全聊天。"
            ),
            PhoneLanguage::English => format!(
                "Ends after {m} min without activity (time while it works does not count). /leave or exit to stop."
            ),
        }
    }

    /// The single optional still-working notice for one request.
    fn still_working(&self, label: &str, minutes: u64) -> String {
        match self.lang {
            PhoneLanguage::Chinese => {
                format!("{label} 仍在处理（已 {minutes} 分钟）。如仍能跟踪，完成后会把结果发到这里。")
            }
            PhoneLanguage::English => format!(
                "{label} still working ({minutes} min so far). The result is sent here when it finishes, as long as it can still be tracked."
            ),
        }
    }

    fn project(&self, alias: &str) -> Option<&ProjectRoute> {
        self.projects.iter().find(|p| p.alias == alias)
    }

    /// Marks a conversation busy. Refuses duplicates and enforces the cap.
    fn claim_thread(&self, thread_id: &str) -> Result<ThreadGuard<'_>, &'static str> {
        let mut busy = lock(&self.busy_threads);
        if busy.contains(thread_id) {
            return Err(self.t(
                "该会话已有一条请求在处理，请等结果后再发。",
                "busy with a pending request; wait for the result.",
            ));
        }
        if busy.len() >= MAX_BUSY_THREADS {
            return Err(self.t(
                "进行中的请求过多，请稍后再试。",
                "too many requests in flight; try later.",
            ));
        }
        busy.insert(thread_id.to_owned());
        Ok(ThreadGuard(self, thread_id.to_owned()))
    }

    fn completion(&self, slot: &RouteSlot, text: &str) -> String {
        self.completion_with(slot.config.allow_text_reply, text)
    }

    fn completion_with(&self, allow_text_reply: bool, text: &str) -> String {
        if allow_text_reply {
            format!("{}\n{}", self.t("完成：", "done:"), redaction::reply(text))
        } else {
            self.t(
                "已完成（仅状态：不发送回答文字。可在 Mac 上开启过滤后的文字回复）。",
                "done (text replies are disabled for this route).",
            )
            .into()
        }
    }
}
