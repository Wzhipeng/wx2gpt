//! A gateway wired to fakes: a phone that records what it was sent, saved
//! access that a test can revoke or narrow, and a Codex that records jobs
//! and can be held mid-run. Nothing leaves the process.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::gateway::config::{Route, RouteMode};
use crate::gateway::copy::{Outcome, PhoneLanguage};
use crate::gateway::intake::{Arrival, Envelope, Intake};
use crate::gateway::phone::Target;
use crate::gateway::ports::{Access, GrantRef, Job, Outbox, Runner};
use crate::gateway::wiring::Wiring;
use crate::gateway::{Gateway, GatewaySetup, Timing, WorkGuard};
use crate::platform::{self, lock};
use crate::wechat::{Account, Delivery, Inbound};

const WEB_THREAD: &str = "11111111-1111-4111-8111-111111111111";
const CONTEXT: &str = "ctx";

/// Records every text; the next sends report `delivery`.
pub struct Phone {
    sent: Mutex<Vec<String>>,
    delivery: Mutex<Delivery>,
}

impl Outbox for Phone {
    fn send(&self, _context: &str, text: &str) -> Delivery {
        lock(&self.sent).push(text.to_owned());
        *lock(&self.delivery)
    }
}

/// Saved access a test can change while work is in flight.
#[derive(Default)]
pub struct Grants {
    expired: Mutex<HashSet<String>>,
    rebound: AtomicBool,
    revision: AtomicU64,
}

impl Grants {
    /// The grant reaches its end; nothing saved changes.
    pub fn expire(&self, alias: &str) {
        lock(&self.expired).insert(alias.to_owned());
    }

    /// Something that decides access was saved: a grant, its reply policy
    /// or Dot consent.
    pub fn change_saved(&self) {
        self.revision.fetch_add(1, Ordering::SeqCst);
    }

    pub fn rebind(&self) {
        self.rebound.store(true, Ordering::SeqCst);
    }
}

impl Access for Grants {
    fn bound(&self) -> bool {
        !self.rebound.load(Ordering::SeqCst)
    }

    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.bound() && !lock(&self.expired).contains(grant.alias)
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }
}

/// Records jobs and answers with `outcome`. While held, a run waits.
pub struct Codex {
    jobs: Mutex<Vec<(Target, String)>>,
    outcome: Mutex<Outcome>,
    held: Mutex<bool>,
    released: Condvar,
}

impl Codex {
    pub fn hold(&self) {
        *lock(&self.held) = true;
    }

    pub fn release(&self) {
        *lock(&self.held) = false;
        self.released.notify_all();
    }

    pub fn jobs(&self) -> Vec<(Target, String)> {
        lock(&self.jobs).clone()
    }
}

impl Runner for Codex {
    fn run(&self, _: &Arc<Gateway>, job: &Job, work: &WorkGuard) -> Outcome {
        lock(&self.jobs).push((job.target.clone(), job.text.clone()));
        work.accept();
        let mut held = lock(&self.held);
        while *held {
            held = self.released.wait(held).unwrap_or_else(|e| e.into_inner());
        }
        lock(&self.outcome).clone()
    }
}

/// The safe chat (default) and one granted conversation nicknamed 支付.
pub struct Rig {
    pub gateway: Arc<Gateway>,
    pub phone: Arc<Phone>,
    pub access: Arc<Grants>,
    pub codex: Arc<Codex>,
    intake: Arc<Intake>,
    next_id: AtomicU64,
}

fn route(alias: &str, mode: RouteMode, thread: Option<&str>, label: Option<&str>) -> Route {
    Route {
        alias: alias.into(),
        mode,
        cwd: "/".into(),
        thread_id: thread.map(str::to_owned),
        allow_existing_permissions: mode == RouteMode::Existing,
        allow_text_reply: true,
        label: label.map(str::to_owned),
    }
}

impl Rig {
    pub fn new() -> Rig {
        let phone = Arc::new(Phone {
            sent: Mutex::new(Vec::new()),
            delivery: Mutex::new(Delivery::Confirmed),
        });
        let access = Arc::new(Grants::default());
        let codex = Arc::new(Codex {
            jobs: Mutex::new(Vec::new()),
            outcome: Mutex::new(Outcome::Answer("支付测试全部通过。".into())),
            held: Mutex::new(false),
            released: Condvar::new(),
        });
        let intake = Arc::new(Intake::default());
        let setup = GatewaySetup {
            routes: vec![
                route("safe", RouteMode::Managed, None, None),
                route("web", RouteMode::Existing, Some(WEB_THREAD), Some("支付")),
            ],
            projects: Vec::new(),
            phone: PhoneLanguage::Chinese,
            timing: Timing::default(),
            dot_events: None,
            dot_enabled: false,
            dot_excerpts: false,
            notify: None,
            access: access.clone(),
            default_alias: Some("safe".into()),
            mac_label: None,
            dispatch_paused: false,
            account: Arc::new(
                Account::new(
                    "fake-im-bot".into(),
                    "owner@fake".into(),
                    "token".into(),
                    String::new(),
                )
                .expect("account"),
            ),
            state_dir: std::env::temp_dir(),
        };
        let gateway = Arc::new(Gateway::new(
            &setup,
            Wiring {
                outbox: phone.clone(),
                runner: codex.clone(),
                intake: intake.clone(),
                events: None,
            },
        ));
        Rig {
            gateway,
            phone,
            access,
            codex,
            intake,
            next_id: AtomicU64::new(1),
        }
    }

    /// One received batch: every text written now, handled in order.
    pub fn batch(&self, texts: &[&str]) {
        let batch = self.intake.received(platform::now_ms());
        for text in texts {
            let message = Inbound {
                message_id: self.next_id.fetch_add(1, Ordering::SeqCst),
                create_ms: platform::now_ms(),
                text: (*text).to_owned(),
                oversize: false,
                context: CONTEXT.into(),
            };
            let arrival = Arrival {
                batch,
                created_ms: message.create_ms,
            };
            self.gateway.dispatch(Envelope { message, arrival });
        }
    }

    pub fn send(&self, text: &str) {
        self.batch(&[text]);
    }

    pub fn deliveries(&self, d: Delivery) {
        *lock(&self.phone.delivery) = d;
    }

    pub fn answer(&self, outcome: Outcome) {
        *lock(&self.codex.outcome) = outcome;
    }

    pub fn sent(&self) -> Vec<String> {
        lock(&self.phone.sent).clone()
    }

    pub fn last(&self) -> String {
        self.sent().last().cloned().unwrap_or_default()
    }

    /// The run stopped handling and sending after access changed.
    pub fn stale(&self) -> bool {
        !self.gateway.access_current()
    }

    /// Requests that reached the runner (or were refused before it, as tasks).
    pub fn tasks(&self) -> usize {
        lock(&self.gateway.tasks).list().count()
    }

    /// How many texts were sent so far; pass it to `reply_after`.
    pub fn mark(&self) -> usize {
        lock(&self.phone.sent).len()
    }

    /// The first text sent after `mark`, waiting for worker threads.
    pub fn reply_after(&self, mark: usize) -> String {
        let end = Instant::now() + Duration::from_secs(5);
        while lock(&self.phone.sent).len() <= mark && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.sent().get(mark).cloned().unwrap_or_default()
    }

    /// The number shown for `label` in the last menu.
    pub fn number_of(&self, label: &str) -> String {
        let menu = self.last();
        menu.lines()
            .find_map(|line| {
                let (n, rest) = line.split_once("  ")?;
                (rest == label && n.chars().all(|c| c.is_ascii_digit())).then(|| n.to_owned())
            })
            .unwrap_or_else(|| panic!("{label} not in menu:\n{menu}"))
    }
}
