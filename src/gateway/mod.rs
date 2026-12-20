//! Foreground gateway: one long-poller thread, one dispatcher (main thread),
//! and per-request route workers so controls and new inputs stay responsive
//! while turns run.
//!
//! Delivery is at-most-once: each inbound message is durably claimed (with the
//! advanced cursor) before any side effect, and nothing is replayed or retried.

mod commands;
pub mod config;
mod dispatch;
mod existing;
mod managed;
mod polling;
mod runtime;
#[cfg(test)]
mod tests;

pub use runtime::{request_stop, run, run_setup};

use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::SystemTime;

use crate::codex::Connection;
use crate::dot::{self, Hub};
use crate::gateway::config::Route;
use crate::platform::lock;
use crate::redaction;
use crate::wechat::{self, Client, Delivery};

/// Everything a gateway run needs, independent of where it was loaded from.
pub struct GatewaySetup {
    pub routes: Vec<Route>,
    pub dot_enabled: bool,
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

struct Gateway {
    client: Client,
    routes: Vec<Arc<RouteSlot>>,
    dot: Option<Arc<Hub>>,
    children: Mutex<Vec<Weak<Connection>>>,
    default_alias: Option<String>,
    selection: Mutex<Option<(String, SystemTime)>>,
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

    fn completion(&self, slot: &RouteSlot, text: &str) -> String {
        if slot.config.allow_text_reply {
            format!("done:\n{}", redaction::reply(text))
        } else {
            "done (text replies are disabled for this route).".into()
        }
    }
}
