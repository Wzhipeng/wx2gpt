//! Start and stop the polling, dispatch and local Dot workers.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::dot;
use crate::gateway::config;
use crate::platform::private_fs;
use crate::platform::{self, lock};
use crate::wechat::checkpoint::{self, CheckpointStore};
use crate::wechat::{self, Client};

use super::copy::PhoneLanguage;
use super::intake::{Envelope, Intake};
use super::polling::{poll_loop, BINDING_REJECTED};
use super::ports::{Configured, Outbox, Runner};
use super::routes::CodexRunner;
use super::wiring::Wiring;
use super::{Gateway, GatewaySetup};

static STOP: AtomicBool = AtomicBool::new(false);
/// Saved access changed while running; a reconnect picks up the new settings.
const ACCESS_CHANGED: &str = "saved access changed; reconnect to apply it";
/// A pause from the phone could not be saved; the Mac must decide.
const PAUSE_UNSAVED: &str = "a pause from the phone could not be saved";
static RESUME: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

fn install_signals() {
    let handler = on_signal as extern "C" fn(libc::c_int);
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, handler as libc::sighandler_t);
        libc::signal(libc::SIGTERM, handler as libc::sighandler_t);
    }
}

pub(super) fn stopping() -> bool {
    STOP.load(Ordering::SeqCst)
}

/// Asks a running gateway to stop (used by the desktop worker on pipe EOF).
pub fn request_stop() {
    STOP.store(true, Ordering::SeqCst);
}

/// The Mac resumed forwarding after a pause from the phone.
pub fn resume_dispatch() {
    RESUME.store(true, Ordering::SeqCst);
}

/// Fixed health labels on stdout; the desktop app reads only these.
pub(super) fn health(state: &str) {
    println!("HEALTH {state}");
}

/// `wx2gpt run DIR --live` (v1 legacy: OpenClaw binding, no default route).
pub fn run(dir: &Path) -> Result<(), String> {
    let config = config::load(dir)?;
    let account = wechat::load_account().map_err(str::to_owned)?;
    run_setup(GatewaySetup {
        phone_approvals: false,
        results_off: Vec::new(),
        routes: config.routes,
        projects: Vec::new(),
        status_only: Vec::new(),
        // The legacy CLI keeps its English replies.
        phone: PhoneLanguage::English,
        timing: super::Timing::default(),
        dot_events: None,
        dot_enabled: config.dot_enabled,
        dot_excerpts: false,
        notify: None,
        access: Arc::new(Configured),
        default_alias: None,
        default_since_ms: 0,
        mac_label: None,
        dispatch_paused: false,
        account: Arc::new(account),
        state_dir: dir.to_owned(),
    })
}

pub fn run_setup(setup: GatewaySetup) -> Result<(), String> {
    let dir = setup.state_dir.as_path();
    private_fs::check_private_dir(dir).map_err(str::to_owned)?;
    if let Some(d) = &setup.default_alias {
        if !setup.routes.iter().any(|r| &r.alias == d) {
            return Err("default route is not configured".into());
        }
    }
    // A later saved change (desktop) replaces this without a restart.
    super::timing::init_current(setup.timing);
    let account = setup.account.clone();
    let _lock = private_fs::BindingLock::acquire(&checkpoint::account_tag(&account.bot))
        .map_err(str::to_owned)?;
    // Distinct bots also must not share a cursor file or replace a live Dot socket.
    let _dir_lock = private_fs::lock_file(&dir.join("gateway.lock"))
        .map_err(|_| "gateway directory locked or unavailable")?;
    let store = CheckpointStore::open(dir, &account.bot, &account.owner, &account.initial_cursor)
        .map_err(str::to_owned)?;
    let client = Client::new(account.clone()).map_err(str::to_owned)?;
    let events = match &setup.dot_events {
        Some(cfg) => Some(
            crate::dot::events::Service::open(dir, &cfg.owner_tag, cfg.secrets.clone())
                .map_err(str::to_owned)?,
        ),
        None => None,
    };
    install_signals();

    let intake = Arc::new(Intake::default());
    let gateway = Arc::new(Gateway::new(
        &setup,
        Wiring {
            outbox: Arc::new(client.clone()) as Arc<dyn Outbox>,
            runner: Arc::new(CodexRunner) as Arc<dyn Runner>,
            intake: intake.clone(),
            events,
        },
    ));
    let _socket = match &gateway.dot {
        Some(hub) => Some(dot::serve(dir, hub.clone(), gateway.clone())?),
        None => None,
    };
    let _events_socket = match &gateway.events {
        Some(service) => Some(crate::dot::events::serve(
            dir,
            service.clone(),
            gateway.clone(),
        )?),
        None => None,
    };
    // Optional and local: a socket problem leaves notifications unavailable
    // (`wx2gpt notify --check` reports it) without stopping the gateway.
    let lang = gateway.lang;
    let _notify_socket = setup.notify.clone().and_then(|gate| {
        let service = crate::notify::Service::new(gate, gateway.clone(), lang);
        crate::notify::serve(dir, Arc::new(service)).ok()
    });
    health("starting");

    let (tx, rx) = mpsc::sync_channel::<Envelope>(64);
    let fatal: Arc<Mutex<Option<&'static str>>> = Arc::new(Mutex::new(None));
    let started = platform::now_ms();
    {
        let fatal = fatal.clone();
        thread::spawn(move || {
            let reason = poll_loop(&client, store, &tx, (&intake, started));
            // Publish the reason before the dispatcher can observe the disconnect.
            *lock(&fatal) = Some(reason);
            // Do not drain buffered commands after credential rejection or a failed checkpoint.
            request_stop();
            drop(tx);
        });
    }
    println!(
        "RUNNING routes={} dot={} (Ctrl-C to stop)",
        gateway.routes.len(),
        if gateway.dot.is_some() { "on" } else { "off" }
    );
    if let Some(inbox) = &gateway.inbox {
        inbox.expire();
    }
    loop {
        if stopping() {
            break;
        }
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(_) if stopping() => break,
            Ok(envelope) => {
                // A resume the Mac sent before this message applies first.
                if RESUME.swap(false, Ordering::SeqCst) {
                    gateway.resume_dispatch();
                }
                gateway.dispatch(envelope)
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                if !stopping() && lock(&fatal).is_none() {
                    *lock(&fatal) = Some("message poller stopped unexpectedly");
                }
                break;
            }
        }
        if !gateway.access_current() {
            *lock(&fatal) = Some(ACCESS_CHANGED);
            break;
        }
        if gateway.pause_unsaved() {
            *lock(&fatal) = Some(PAUSE_UNSAVED);
            break;
        }
        gateway.sweep_dot();
        gateway.expire_actions();
        if let Some(inbox) = &gateway.inbox {
            inbox.expire();
        }
        gateway.run_due();
        gateway.sweep_pending_jobs();
        if RESUME.swap(false, Ordering::SeqCst) {
            gateway.resume_dispatch();
        }
    }
    STOP.store(true, Ordering::SeqCst);
    gateway.kill_children();
    println!("STOPPED");
    let reason = lock(&fatal).take();
    match reason {
        Some(reason) if reason != "stopped" => {
            health(match reason {
                BINDING_REJECTED => "revoked",
                ACCESS_CHANGED => "access-changed",
                PAUSE_UNSAVED => "pause-unsaved",
                _ => "failed",
            });
            Err(reason.to_owned())
        }
        _ => {
            health("stopped");
            Ok(())
        }
    }
}
