//! A gateway wired to fakes: a phone that records what it was sent, saved
//! access that a test can revoke or narrow, and a Codex that records jobs
//! and can be held mid-run. Nothing leaves the process.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::codex::ToolPolicy;
use crate::gateway::config::{Route, RouteMode};
use crate::gateway::copy::{Outcome, PhoneLanguage};
use crate::gateway::intake::{Arrival, Envelope, Intake};
use crate::gateway::phone::Target;
use crate::gateway::ports::{Access, AccessView, GrantRef, Job, Outbox, Runner};
use crate::gateway::wiring::Wiring;
use crate::gateway::{Gateway, GatewaySetup, ProjectRoute, Timing, WorkGuard};
use crate::platform::{self, lock};
use crate::wechat::{Account, Delivery, Inbound};

const WEB_THREAD: &str = "11111111-1111-4111-8111-111111111111";
const CONTEXT: &str = "ctx";

/// Records every text; the next sends report `delivery`.
pub struct Phone {
    sent: Mutex<Vec<String>>,
    delivery: Mutex<Delivery>,
    /// Files that were sent (after the check that follows the upload), as
    /// their WeChat name and size.
    pub files: Mutex<Vec<(String, usize)>>,
}

impl Outbox for Phone {
    fn send(&self, _context: &str, text: &str) -> Delivery {
        lock(&self.sent).push(text.to_owned());
        *lock(&self.delivery)
    }

    fn send_file(
        &self,
        _context: &str,
        file: &crate::wechat::Attachment,
        still_allowed: &dyn Fn() -> bool,
    ) -> crate::gateway::ports::FileDelivery {
        if !still_allowed() {
            return crate::gateway::ports::FileDelivery::Withheld;
        }
        lock(&self.files).push((file.kind().label().to_owned(), file.len()));
        crate::gateway::ports::FileDelivery::Sent(*lock(&self.delivery))
    }
}

/// Saved access a test can change while work is in flight.
#[derive(Default)]
pub struct Grants {
    pub schedules: AtomicBool,
    expired: Mutex<HashSet<String>>,
    rebound: AtomicBool,
    revision: AtomicU64,
    /// The pause as saved.
    saved_pause: AtomicBool,
    /// Saving a pause fails, like a busy or unwritable settings file.
    unsaveable: AtomicBool,
    /// Grant reads, like loads of desktop.json: one per `granted` and
    /// one per `view`.
    reads: AtomicU64,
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

    pub fn saved_pause(&self) -> bool {
        self.saved_pause.load(Ordering::SeqCst)
    }

    /// The Mac saved a resume.
    pub fn resume_saved(&self) {
        self.saved_pause.store(false, Ordering::SeqCst);
    }

    pub fn fail_saving(&self) {
        self.unsaveable.store(true, Ordering::SeqCst);
    }

    /// Grant reads so far.
    pub fn reads(&self) -> u64 {
        self.reads.load(Ordering::SeqCst)
    }
}

/// The fake settings as read once.
struct Read {
    bound: bool,
    expired: HashSet<String>,
}

impl AccessView for Read {
    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.bound && !self.expired.contains(grant.alias)
    }
}

impl Access for Grants {
    fn schedules_enabled(&self) -> bool {
        self.schedules.load(Ordering::SeqCst)
    }

    fn bound(&self) -> bool {
        !self.rebound.load(Ordering::SeqCst)
    }

    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.view().granted(grant)
    }

    fn revision(&self) -> u64 {
        self.revision.load(Ordering::SeqCst)
    }

    fn pause(&self) -> Result<(), &'static str> {
        if self.unsaveable.load(Ordering::SeqCst) || !self.bound() {
            return Err("not saved");
        }
        self.saved_pause.store(true, Ordering::SeqCst);
        Ok(())
    }

    fn paused(&self) -> bool {
        self.saved_pause.load(Ordering::SeqCst)
    }

    fn view(&self) -> Box<dyn AccessView + '_> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Box::new(Read {
            bound: self.bound(),
            expired: lock(&self.expired).clone(),
        })
    }
}

enum Held {
    All,
    Chat(Target),
}

/// Records jobs and answers with `outcome`. While held, a run waits.
pub struct Codex {
    jobs: Mutex<Vec<(Target, String)>>,
    outcome: Mutex<Outcome>,
    held: Mutex<Option<Held>>,
    released: Condvar,
    /// Codex now reports a different account or project.
    pub account_changed: AtomicBool,
    /// Saved access changes while Codex is checked for the n-th time from
    /// now, like a revoke that lands while Codex is slow to answer.
    pub change_on_check: Mutex<Option<(usize, Arc<Grants>)>>,
    /// Files the fake task saves into the folder named in a delivery
    /// request, as (name, bytes).
    pub saves: Mutex<Vec<(String, Vec<u8>)>>,
}

impl Codex {
    pub fn hold(&self) {
        *lock(&self.held) = Some(Held::All);
    }

    pub fn hold_chat(&self, target: Target) {
        *lock(&self.held) = Some(Held::Chat(target));
    }

    pub fn wait_for_jobs(&self, expected: usize) {
        let end = Instant::now() + Duration::from_secs(5);
        while lock(&self.jobs).len() < expected && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(lock(&self.jobs).len(), expected);
    }

    pub fn release(&self) {
        *lock(&self.held) = None;
        self.released.notify_all();
    }

    pub fn jobs(&self) -> Vec<(Target, String)> {
        lock(&self.jobs).clone()
    }
}

impl Runner for Codex {
    fn same_codex_side(&self, _: &Gateway, _: &Target) -> bool {
        if let Some((checks_left, grants)) = lock(&self.change_on_check).as_mut() {
            *checks_left -= 1;
            if *checks_left == 0 {
                grants.change_saved();
            }
        }
        !self.account_changed.load(Ordering::SeqCst)
    }

    fn run(&self, _: &Arc<Gateway>, job: &Job, work: &WorkGuard) -> Outcome {
        lock(&self.jobs).push((job.target.clone(), job.text.clone()));
        work.accept();
        // Like a queued request: it is known as one Codex message.
        work.sent(WEB_THREAD, "client-1");
        // A delivery request names its folder; save the planned files there.
        if let Some(dir) = job
            .text
            .split_once("directly in ")
            .and_then(|(_, rest)| rest.split_once(" (no subfolders"))
            .map(|(dir, _)| std::path::PathBuf::from(dir))
        {
            for (name, bytes) in lock(&self.saves).iter() {
                std::fs::write(dir.join(name), bytes).expect("save");
            }
        }
        let mut held = lock(&self.held);
        while match held.as_ref() {
            Some(Held::All) => true,
            Some(Held::Chat(target)) => target == &job.target,
            None => false,
        } {
            held = self.released.wait(held).unwrap_or_else(|e| e.into_inner());
        }
        lock(&self.outcome).clone()
    }
}

/// The safe chat (default) and one granted conversation nicknamed 支付.
/// How a [`Rig`] is set up; the default shares only 安全聊天 and 支付.
#[derive(Default)]
struct Options<'a> {
    status_only: Vec<String>,
    projects: Vec<ProjectRoute>,
    since: u64,
    tools: Option<ToolPolicy>,
    results_cwd: Option<&'a str>,
    dot: bool,
}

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
        deliver_results: false,
        alias: alias.into(),
        mode,
        cwd: "/".into(),
        thread_id: thread.map(str::to_owned),
        allow_existing_permissions: mode == RouteMode::Existing,
        allow_text_reply: true,
        label: label.map(str::to_owned),
        codex_account: None,
        tools: None,
    }
}

/// The default chat's alias on a paired Mac: not one a user can type.
pub const INTERNAL_DEFAULT: &str = "_default";

/// A shared project 商城 (alias `shop`) that allows text replies.
pub const SHOP_PROJECT: &str = "22222222-2222-4222-8222-222222222222";

impl Rig {
    pub fn new() -> Rig {
        Rig::with_since(0)
    }

    /// A rig whose default chat refuses text written before `since` ms.
    pub fn with_since(since: u64) -> Rig {
        Rig::build(Options {
            since,
            ..Options::default()
        })
    }

    /// 支付 returns changes and files, its folder being `cwd`.
    pub fn with_results(cwd: &str) -> Rig {
        Rig::build(Options {
            results_cwd: Some(cwd),
            ..Options::default()
        })
    }

    /// A desktop rig whose default chat is the internal route
    /// [`INTERNAL_DEFAULT`] with tools, as a paired Mac sets up.
    pub fn with_default_chat(since: u64) -> Rig {
        Rig::build(Options {
            since,
            tools: Some(ToolPolicy::Mac),
            ..Options::default()
        })
    }

    /// A desktop rig whose default chat follows Codex with approvals on
    /// the phone turned on.
    pub fn with_phone_approvals() -> Rig {
        Rig::build(Options {
            tools: Some(ToolPolicy::FollowCodex),
            ..Options::default()
        })
    }

    /// Dot is turned on (local only, nothing is connected).
    pub fn with_dot() -> Rig {
        Rig::build(Options {
            dot: true,
            ..Options::default()
        })
    }

    /// Also shares the project 商城.
    pub fn with_project() -> Rig {
        Rig::with_project_status_only(&[])
    }

    /// Shares 商城, with some of its chats restricted to status only by a
    /// single grant that cannot be used itself (one waiting for review).
    pub fn with_project_status_only(threads: &[&str]) -> Rig {
        Rig::build(Options {
            status_only: threads.iter().map(|t| t.to_string()).collect(),
            projects: vec![ProjectRoute {
                deliver_results: false,
                alias: "shop".into(),
                project_id: SHOP_PROJECT.into(),
                root: "/".into(),
                name: "商城".into(),
                label: None,
                allow_text_reply: true,
                codex_account: "acct".into(),
            }],
            ..Options::default()
        })
    }

    fn build(options: Options) -> Rig {
        let Options {
            status_only,
            projects,
            since,
            tools,
            results_cwd,
            dot,
        } = options;
        let phone = Arc::new(Phone {
            sent: Mutex::new(Vec::new()),
            delivery: Mutex::new(Delivery::Confirmed),
            files: Mutex::new(Vec::new()),
        });
        let access = Arc::new(Grants::default());
        let codex = Arc::new(Codex {
            jobs: Mutex::new(Vec::new()),
            outcome: Mutex::new(Outcome::Answer("支付测试全部通过。".into())),
            held: Mutex::new(None),
            released: Condvar::new(),
            account_changed: AtomicBool::new(false),
            change_on_check: Mutex::new(None),
            saves: Mutex::new(Vec::new()),
        });
        let intake = Arc::new(Intake::default());
        let mut routes = vec![
            route("safe", RouteMode::Managed, None, None),
            route("web", RouteMode::Existing, Some(WEB_THREAD), Some("支付")),
        ];
        if let Some(cwd) = results_cwd {
            routes[1].deliver_results = true;
            routes[1].cwd = cwd.into();
        }
        let default_alias = match tools {
            Some(policy) => {
                let mut chat = route(INTERNAL_DEFAULT, RouteMode::Managed, None, None);
                chat.tools = Some(policy);
                routes.push(chat);
                INTERNAL_DEFAULT
            }
            None => "safe",
        };
        let setup = GatewaySetup {
            phone_approvals: tools == Some(ToolPolicy::FollowCodex),
            results_off: Vec::new(),
            routes,
            projects,
            status_only,
            phone: PhoneLanguage::Chinese,
            timing: Timing::default(),
            dot_events: None,
            dot_enabled: dot,
            dot_excerpts: false,
            notify: None,
            access: access.clone(),
            default_alias: Some(default_alias.into()),
            default_since_ms: since,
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
                incoming: None,
                context: CONTEXT.into(),
            };
            let arrival = Arrival {
                batch,
                created_ms: message.create_ms,
            };
            self.gateway.dispatch(Envelope { message, arrival });
        }
    }

    pub fn voice(&self, text: &str) {
        let created_ms = platform::now_ms();
        let batch = self.intake.received(created_ms);
        self.gateway.receive_media(
            crate::wechat::Incoming::Voice(Some(text.into())),
            CONTEXT,
            Arrival { batch, created_ms },
        );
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
