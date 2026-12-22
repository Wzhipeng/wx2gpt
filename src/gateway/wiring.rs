//! Building a gateway from its settings and what it is connected to. The
//! run uses WeChat, Codex and the Dot event service; tests pass fakes
//! through the same constructor.

use std::collections::HashSet;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use crate::dot::{events, Hub};
use crate::platform::{self, local_time::LocalTime};

use super::intake::Intake;
use super::labels::Names;
use super::phone::PhoneState;
use super::ports::{Outbox, Runner};
use super::tasks::TaskBook;
use super::{Gateway, GatewaySetup, RouteRuntime, RouteSlot};

/// Where a gateway sends, how it runs requests, and its Dot event service.
pub(super) struct Wiring {
    pub outbox: Arc<dyn Outbox>,
    pub runner: Arc<dyn Runner>,
    pub intake: Arc<Intake>,
    pub events: Option<Arc<events::Service>>,
}

impl Gateway {
    /// Account, state directory and timing in `setup` are the caller's to
    /// use; everything else shapes this gateway.
    pub(super) fn new(setup: &GatewaySetup, wiring: Wiring) -> Gateway {
        let started = platform::now_ms() / 1000;
        let remembers_topics = setup.dot_excerpts && wiring.events.is_some();
        let mut gateway = Gateway {
            outbox: wiring.outbox,
            access: setup.access.clone(),
            runner: wiring.runner,
            intake: wiring.intake,
            names: Names::new(
                &setup.routes,
                &setup.projects,
                setup.default_alias.as_deref(),
            ),
            routes: setup
                .routes
                .iter()
                .map(|config| {
                    Arc::new(RouteSlot {
                        config: config.clone(),
                        runtime: Mutex::new(RouteRuntime::default()),
                    })
                })
                .collect(),
            projects: setup.projects.clone(),
            status_only: setup.status_only.iter().cloned().collect(),
            results_off: setup.results_off.iter().cloned().collect(),
            lang: setup.phone,
            dot: setup.dot_enabled.then(|| Arc::new(Hub::new())),
            events: wiring.events,
            topics: remembers_topics.then(|| Mutex::new(events::Excerpts::default())),
            notify: setup.notify.clone(),
            children: Mutex::new(Vec::new()),
            default_alias: setup.default_alias.clone(),
            default_since_ms: setup.default_since_ms,
            mac_label: setup.mac_label.clone(),
            phone: Mutex::new(PhoneState::default()),
            actions: Mutex::default(),
            storage: super::storage::Store::open(setup),
            inbox: setup
                .default_alias
                .as_ref()
                .map(|_| super::actions::inbox::Inbox::new(&setup.state_dir)),
            tasks: Mutex::new(TaskBook::new(
                started,
                LocalTime::at(started).map(|t| t.day),
            )),
            dispatch_paused: AtomicBool::new(setup.dispatch_paused),
            pause_unsaved: AtomicBool::new(false),
            busy_threads: Mutex::new(HashSet::new()),
            pending_jobs: Mutex::default(),
            loading: AtomicBool::new(false),
            results_busy: AtomicBool::new(false),
            reviewing: AtomicBool::new(false),
            health_busy: AtomicBool::new(false),
            phone_approvals: setup.phone_approvals,
            approval: Mutex::new(None),
            access_revision: setup.access.revision(),
            stale: AtomicBool::new(false),
        };
        gateway.restore_tasks();
        gateway.restore_actions();
        gateway
    }
}
