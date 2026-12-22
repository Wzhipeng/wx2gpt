//! Desktop app storage in `~/.wx2gpt/desktop` (0700), independent of the v1
//! CLI config dirs and of OpenClaw.
//!
//! - `desktop.json` (0600): binding metadata (bot id, owner id), opt-in flags
//!   and owner-bound project grants. No token.
//! - The bot token lives only in the macOS Keychain (generic password).
//! - `state.json`: cursor and dedup claims for the current binding.
//! - `chat/`: empty private working directory for the managed "safe" route.
//! - `default-chat/`: private working directory of the default chat when it
//!   may use tools.

mod chat;
mod dot_cloud;
mod gates;
mod grants;
mod replies;
pub use chat::{ChatMode, DEFAULT_ALIAS};
pub use dot_cloud::DotCloud;
pub use gates::{DesktopAccess, NotifyGate};
pub use grants::{valid_label, Expiry, GrantOptions, NewProject, MAX_GRANTS, MAX_PROJECT_GRANTS};
pub use replies::ReplyLevel;

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::keychain::Secrets;
use crate::gateway::config::{self, Config, Route, RouteMode};
use crate::gateway::{GatewaySetup, PhoneLanguage, ProjectRoute, Timing};
use crate::platform::private_fs;
use crate::wechat::checkpoint;
use crate::wechat::pairing::Confirmed;
use crate::wechat::Account;

pub const SAFE_ALIAS: &str = "safe";

const META_NAME: &str = "desktop.json";
/// Serializes every settings change between the app and the worker.
const LOCK_NAME: &str = "desktop.lock";
const LOCK_WAIT: Duration = Duration::from_secs(3);
/// How long the app's main thread may wait for the settings lock.
const QUICK_WAIT: Duration = Duration::from_millis(100);
const MAX_META: u64 = 256 << 10;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BindingMeta {
    pub bot: String,
    pub owner: String,
    pub paired_ms: u64,
    /// The iLink origin pairing confirmed, when it is not the fixed host.
    /// Checked again before every use; old profiles have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// The owner's choice for the default chat; none for a binding saved
    /// before 0.9.3, which acts as read only until a choice is made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatMode>,
    /// When the current choice was made, Unix ms. Messages written before
    /// it never run in a chat that may use tools.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub chat_since_ms: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

impl BindingMeta {
    /// The level in force. A tools level counts only with a valid period
    /// start (positive, not before pairing); without one, or without any
    /// choice (saved before 0.9.3), the chat is read only.
    pub fn chat_mode(&self) -> ChatMode {
        match self.chat {
            Some(m) if m.tools().is_none() || self.chat_period_ok() => m,
            _ => ChatMode::ReadOnly,
        }
    }

    fn chat_period_ok(&self) -> bool {
        self.chat_since_ms > 0 && self.chat_since_ms >= self.paired_ms
    }

    /// No usable choice yet: never asked, or a tools level that cannot be
    /// trusted. The owner is asked once on this Mac.
    pub fn needs_chat_choice(&self) -> bool {
        self.chat
            .is_none_or(|m| m.tools().is_some() && !self.chat_period_ok())
    }
}

/// A locally approved existing conversation, bound to one bot + owner.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub alias: String,
    pub thread_id: String,
    pub cwd: String,
    pub allow_text_reply: bool,
    pub owner_tag: String,
    /// A new grant must never inherit a previously revoked schedule.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub generation: u64,
    /// Optional short nickname shown on the phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional end of the grant, Unix ms. An expired grant is inert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
    /// Salted digest of the Codex account and workspace it was granted
    /// under. Grants saved before 0.9.1 have none: they are kept but unused
    /// until the owner reviews them again on the Mac.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub codex_account: Option<String>,
    /// Opt-in: a task's file changes and the files it delivers may come
    /// back to WeChat. Only with text replies; see [`Grant::returns_results`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub results: bool,
}

impl Grant {
    /// Changes and delivered files come back: opted in, and answers may.
    pub fn returns_results(&self) -> bool {
        self.results && self.allow_text_reply && !self.needs_review()
    }

    /// Saved before grants were tied to a Codex account; never used until
    /// reviewed again on the Mac.
    pub fn needs_review(&self) -> bool {
        self.codex_account.is_none()
    }
}

/// A locally approved Codex project. Current and future conversations in its
/// single root are reachable, bound to one WeChat owner and one Codex account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProjectGrant {
    pub alias: String,
    pub project_id: String,
    pub root: String,
    /// Sanitized display name, shown on the phone instead of the path.
    pub name: String,
    pub allow_text_reply: bool,
    pub owner_tag: String,
    /// A new grant must never inherit a previously revoked schedule.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub generation: u64,
    /// Salted digest of the Codex user and workspace at grant time.
    pub codex_account: String,
    /// Optional short nickname shown on the phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Optional end of the grant, Unix ms. An expired grant is inert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_ms: Option<u64>,
    /// Opt-in, as for [`Grant::results`].
    #[serde(default, skip_serializing_if = "is_false")]
    pub results: bool,
}

impl ProjectGrant {
    /// Changes and delivered files come back: opted in, and answers may.
    pub fn returns_results(&self) -> bool {
        self.results && self.allow_text_reply
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

/// Local notification limits. Conservative by default; quiet hours hold
/// back everything except alerts.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct NotifyPolicy {
    /// Sends per hour.
    pub hourly_cap: u32,
    /// Quiet hours as minutes since local midnight, `[start, end)`.
    pub quiet: Option<(u32, u32)>,
}

impl Default for NotifyPolicy {
    fn default() -> NotifyPolicy {
        NotifyPolicy {
            hourly_cap: crate::notify::limits::DEFAULT_PER_WINDOW,
            quiet: None,
        }
    }
}

impl NotifyPolicy {
    pub fn valid(&self) -> bool {
        (1..=crate::notify::limits::MAX_PER_WINDOW).contains(&self.hourly_cap)
            && self
                .quiet
                .is_none_or(|(a, b)| a < 1440 && b < 1440 && a != b)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub version: u32,
    pub binding: Option<BindingMeta>,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub keep_awake: bool,
    #[serde(default)]
    pub grants: Vec<Grant>,
    #[serde(default)]
    pub project_grants: Vec<ProjectGrant>,
    /// Phone replies in English instead of Simplified Chinese.
    #[serde(default)]
    pub phone_english: bool,
    /// Opt-in Dot through OpenAI MCP Events. Off by default.
    #[serde(default)]
    pub dot_events: bool,
    /// Conversation timing and menu preferences. Not part of access: saving
    /// them never restarts or stops the worker.
    #[serde(default)]
    pub timing: Timing,
    /// Opt-in local notifications (`wx2gpt notify --stdin`). Off by default,
    /// for existing profiles and after every new pairing.
    #[serde(default)]
    pub notifications: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub schedules: bool,
    #[serde(default)]
    pub notify_policy: NotifyPolicy,
    /// Opt-in: remember short excerpts of today's Dot messages in memory.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dot_excerpts: bool,
    /// Optional friendly name of this Mac for the phone health check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mac_label: Option<String>,
    /// Forwarding was paused from the phone; only the Mac resumes it.
    #[serde(default, skip_serializing_if = "is_false")]
    pub dispatch_paused: bool,
    /// Opt-in: in Follow Codex, the default chat's command approvals are
    /// asked on the paired phone instead of declined. Off by default.
    #[serde(default, skip_serializing_if = "is_false")]
    pub phone_approvals: bool,
    /// Dot's cloud access, once set up on the Dot page. Never a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dot_cloud: Option<DotCloud>,
}

impl Profile {
    /// Phone approvals apply: opted in and the default chat follows Codex.
    pub fn approvals_on_phone(&self) -> bool {
        self.phone_approvals
            && self
                .binding
                .as_ref()
                .is_some_and(|b| b.chat_mode() == ChatMode::FollowCodex)
    }

    /// Drops opt-ins whose preconditions are gone, so they never come back
    /// by themselves: results on a status-only grant or one waiting for
    /// review (so reviewing or changing it later starts from off), and phone
    /// approvals once the default chat stops following Codex or the
    /// pairing ends.
    fn settle_opt_ins(&mut self) {
        for g in &mut self.grants {
            g.results &= g.allow_text_reply && !g.needs_review();
        }
        for g in &mut self.project_grants {
            g.results &= g.allow_text_reply;
        }
        self.phone_approvals = self.approvals_on_phone();
        if !self.dot_events || self.binding.is_none() {
            self.dot_cloud = None;
        }
    }
}

impl Default for Profile {
    fn default() -> Profile {
        Profile {
            version: 1,
            binding: None,
            auto_start: false,
            keep_awake: false,
            grants: Vec::new(),
            project_grants: Vec::new(),
            phone_english: false,
            dot_events: false,
            timing: Timing::default(),
            notifications: false,
            schedules: false,
            notify_policy: NotifyPolicy::default(),
            dot_excerpts: false,
            mac_label: None,
            dispatch_paused: false,
            phone_approvals: false,
            dot_cloud: None,
        }
    }
}

impl Profile {
    /// Changed power preferences can be applied live. Changed permissions
    /// must stop the worker, which holds its own copy of the prior grants.
    pub fn same_access(&self, other: &Profile) -> bool {
        self.binding.is_some()
            && self.binding == other.binding
            && self.grants == other.grants
            && self.project_grants == other.project_grants
            && self.phone_english == other.phone_english
            && self.dot_events == other.dot_events
            && self.dot_excerpts == other.dot_excerpts
            && self.mac_label == other.mac_label
            && self.approvals_on_phone() == other.approvals_on_phone()
    }

    fn valid(&self) -> bool {
        self.version == 1
            && self.notify_policy.valid()
            && self.mac_label.as_deref().is_none_or(valid_label)
            && self.dot_cloud.as_ref().is_none_or(DotCloud::valid)
            && self
                .grants
                .iter()
                .all(|g| g.label.as_deref().is_none_or(valid_label))
            && self
                .project_grants
                .iter()
                .all(|g| g.label.as_deref().is_none_or(valid_label))
            && self.grants.len() <= grants::MAX_GRANTS
            && self.project_grants.len() <= grants::MAX_PROJECT_GRANTS
            && match self.binding.as_ref() {
                Some(binding) => crate::wechat::binding_ok(&binding.bot, &binding.owner),
                None => {
                    !self.auto_start
                        && !self.dot_events
                        && self.dot_cloud.is_none()
                        && !self.dot_excerpts
                        && !self.dispatch_paused
                        && !self.notifications
                        && !self.schedules
                        && self.grants.is_empty()
                        && self.project_grants.is_empty()
                }
            }
    }
}

#[derive(Clone)]
pub struct ProfileStore {
    dir: PathBuf,
}

fn remove_if_exists(path: &Path) -> Result<(), &'static str> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err("could not remove old state"),
    }
}

impl ProfileStore {
    /// `~/.wx2gpt/desktop`, created 0700 if missing; never a symlink.
    pub fn open() -> Result<ProfileStore, &'static str> {
        let base = private_fs::home_dir()?.join(".wx2gpt");
        private_fs::ensure_private_dir(&base)?;
        let dir = base.join("desktop");
        private_fs::ensure_private_dir(&dir)?;
        Ok(ProfileStore { dir })
    }

    /// An existing private directory (tests).
    #[cfg(test)]
    pub fn at(dir: &Path) -> Result<ProfileStore, &'static str> {
        private_fs::check_private_dir(dir)?;
        Ok(ProfileStore {
            dir: dir.to_owned(),
        })
    }

    /// Single-instance lock for the desktop app.
    pub fn app_lock(&self) -> Result<fs::File, &'static str> {
        private_fs::lock_file(&self.dir.join("app.lock")).map_err(|_| "wx2gpt is already running")
    }

    pub fn load(&self) -> Result<Profile, &'static str> {
        private_fs::check_private_dir(&self.dir)?;
        match private_fs::read_private_opt(&self.dir.join(META_NAME), MAX_META)? {
            None => Ok(Profile::default()),
            Some(bytes) => {
                let meta: Profile =
                    serde_json::from_slice(&bytes).map_err(|_| "desktop.json is invalid")?;
                if !meta.valid() {
                    return Err("desktop.json is invalid");
                }
                Ok(meta)
            }
        }
    }

    /// The one way settings change: under an exclusive lock shared by the
    /// app and the worker, read the saved settings, apply `change` and save.
    /// Nothing is written if `change` fails, so a concurrent change (a pause
    /// from the phone, a revoke on the Mac) is never overwritten by an older
    /// copy.
    pub(super) fn update<T>(
        &self,
        change: impl FnOnce(&mut Profile) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        self.update_within(LOCK_WAIT, change)
    }

    /// `update` with its own bound on waiting for the lock, for callers on
    /// the main thread that must not stall.
    fn update_within<T>(
        &self,
        wait: Duration,
        change: impl FnOnce(&mut Profile) -> Result<T, &'static str>,
    ) -> Result<T, &'static str> {
        let _lock = private_fs::lock_file_wait(&self.dir.join(LOCK_NAME), wait)
            .map_err(|_| "desktop settings are busy; try again")?;
        let mut meta = self.load()?;
        // Before, so a stale opt-in in the file cannot carry into the
        // change; after, for opt-ins the change itself ends.
        meta.settle_opt_ins();
        let out = change(&mut meta)?;
        meta.settle_opt_ins();
        self.save(&meta)?;
        Ok(out)
    }

    fn save(&self, meta: &Profile) -> Result<(), &'static str> {
        let bytes = serde_json::to_vec_pretty(meta).map_err(|_| "encode failed")?;
        if !meta.valid() || bytes.len() as u64 > MAX_META {
            return Err("invalid or oversized desktop settings");
        }
        private_fs::write_private_atomic(&self.dir, META_NAME, &bytes)
    }

    fn chat_dir(&self) -> Result<String, &'static str> {
        self.private_dir("chat")
    }

    /// The default chat's own folder when it may use tools, apart from the
    /// safe chat's.
    pub fn default_chat_dir(&self) -> Result<String, &'static str> {
        self.private_dir("default-chat")
    }

    fn private_dir(&self, name: &str) -> Result<String, &'static str> {
        let dir = self.dir.join(name);
        private_fs::ensure_private_dir(&dir)?;
        let s = dir.to_str().ok_or("invalid chat directory")?;
        config::real_canon(s).ok_or("invalid chat directory")
    }

    /// Saves a confirmed pairing. Never replaces an existing binding, and
    /// starts with no grants and no state from any previous owner.
    pub fn save_binding(
        &self,
        secrets: &dyn Secrets,
        c: &Confirmed,
        chat: ChatMode,
        now_ms: u64,
    ) -> Result<(), &'static str> {
        if now_ms == 0 {
            return Err("the clock is not set");
        }
        let stored = std::cell::Cell::new(false);
        let saved = self.update(|meta| {
            if meta.binding.is_some() {
                return Err("already paired; forget the current pairing first");
            }
            remove_if_exists(&self.dir.join(checkpoint::STATE_NAME))?;
            remove_if_exists(&self.dir.join("tasks.json"))?;
            remove_if_exists(&self.dir.join("shortcuts.json"))?;
            crate::gateway::discard_incoming(&self.dir)?;
            secrets.set(&c.bot, &c.token)?;
            stored.set(true);
            meta.binding = Some(BindingMeta {
                bot: c.bot.clone(),
                owner: c.owner.clone(),
                paired_ms: now_ms,
                base: Some(c.base.clone()).filter(|b| b != crate::wechat::DEFAULT_BASE),
                chat: Some(chat),
                chat_since_ms: now_ms,
            });
            meta.grants.clear();
            meta.project_grants.clear();
            meta.auto_start = false;
            meta.dot_events = false;
            meta.dot_excerpts = false;
            meta.schedules = false;
            meta.notifications = false;
            meta.dispatch_paused = false;
            meta.phone_approvals = false;
            Ok(())
        });
        if saved.is_err() && stored.get() {
            let _ = secrets.delete(&c.bot);
        }
        saved
    }

    /// Saves the default chat level for the current binding. A change starts
    /// a new period; choosing the same level again changes nothing.
    pub fn set_chat_mode(&self, mode: ChatMode, now_ms: u64) -> Result<(), &'static str> {
        if now_ms == 0 {
            return Err("the clock is not set");
        }
        self.update(|meta| {
            let b = meta.binding.as_mut().ok_or("not paired")?;
            if b.chat != Some(mode) || b.needs_chat_choice() {
                b.chat = Some(mode);
                // Always later than the previous period and the pairing, even
                // if the clock went back.
                let after_last = b
                    .chat_since_ms
                    .checked_add(1)
                    .ok_or("the clock is not valid")?;
                b.chat_since_ms = now_ms.max(after_last).max(b.paired_ms);
            }
            Ok(())
        })
    }

    /// Removes the token, state and every grant. Fails closed: metadata is
    /// only cleared after the Keychain item is gone. A pause is cleared too:
    /// forgetting is an explicit decision on the Mac, like resuming.
    pub fn forget(&self, secrets: &dyn Secrets) -> Result<(), &'static str> {
        self.update(|meta| {
            if let Some(b) = &meta.binding {
                secrets.delete(&b.bot)?;
            }
            remove_if_exists(&self.dir.join(checkpoint::STATE_NAME))?;
            remove_if_exists(&self.dir.join("tasks.json"))?;
            remove_if_exists(&self.dir.join("shortcuts.json"))?;
            crate::gateway::discard_incoming(&self.dir)?;
            *meta = Profile {
                keep_awake: meta.keep_awake,
                phone_english: meta.phone_english,
                timing: meta.timing,
                mac_label: meta.mac_label.take(),
                ..Profile::default()
            };
            Ok(())
        })
    }

    pub fn set_schedules(&self, expected: &BindingMeta, on: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            if meta.binding.as_ref() != Some(expected) {
                return Err("access changed");
            }
            meta.schedules = on;
            Ok(())
        })
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Remembering today's Dot excerpts needs Dot and a pairing.
    pub fn set_dot_excerpts(&self, enabled: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            meta.dot_excerpts = enabled && meta.binding.is_some();
            Ok(())
        })
    }

    /// A friendly name for this Mac, or none.
    pub fn set_mac_label(&self, label: Option<&str>) -> Result<(), &'static str> {
        let label = label.map(str::trim).filter(|l| !l.is_empty());
        if label.is_some_and(|l| !valid_label(l)) {
            return Err("name must be 1-16 plain characters");
        }
        self.update(|meta| {
            meta.mac_label = label.map(str::to_owned);
            Ok(())
        })
    }

    /// Records a pause from the phone, or clears it when the Mac resumes.
    pub fn set_dispatch_paused(&self, paused: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            meta.dispatch_paused = paused && meta.binding.is_some();
            Ok(())
        })
    }

    /// A pause from the phone of exactly the pairing a worker started
    /// with (`binding` as saved then), saved before the phone is told it
    /// worked. Another pairing, including a re-pair by the same owner, is
    /// never paused (or resumed) by an older worker; this is checked under
    /// the settings lock, after any wait for it.
    pub fn pause_for(&self, binding: &BindingMeta) -> Result<(), &'static str> {
        self.pause_within(LOCK_WAIT, binding)
    }

    /// `pause_for` that gives up quickly, for the app's main thread.
    pub fn pause_now(&self, binding: &BindingMeta) -> Result<(), &'static str> {
        self.pause_within(QUICK_WAIT, binding)
    }

    fn pause_within(&self, wait: Duration, binding: &BindingMeta) -> Result<(), &'static str> {
        self.update_within(wait, |meta| {
            if meta.binding.as_ref() != Some(binding) {
                return Err("the pairing changed");
            }
            meta.dispatch_paused = true;
            Ok(())
        })
    }

    pub fn set_notify_policy(&self, policy: NotifyPolicy) -> Result<(), &'static str> {
        if !policy.valid() {
            return Err("notification limits out of range");
        }
        self.update(|meta| {
            meta.notify_policy = policy;
            Ok(())
        })
    }

    /// Dot stays off unless paired; turning it off is handled by the worker,
    /// which removes the subscription and its secret on its next start.
    pub fn set_dot_events(&self, enabled: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            meta.dot_events = enabled && meta.binding.is_some();
            Ok(())
        })
    }

    /// Saves how Dot reaches the cloud. Only while Dot is on and paired;
    /// `None` clears it.
    pub fn set_dot_cloud(&self, cloud: Option<DotCloud>) -> Result<(), &'static str> {
        if cloud.as_ref().is_some_and(|c| !c.valid()) {
            return Err("invalid Dot connection settings");
        }
        self.update(|meta| {
            if cloud.is_some() && (!meta.dot_events || meta.binding.is_none()) {
                return Err("Dot is off");
            }
            meta.dot_cloud = cloud;
            Ok(())
        })
    }

    /// Notifications stay off unless paired. The worker rechecks this before
    /// every notification, so changing it needs no restart and never
    /// interrupts phone work.
    pub fn set_notifications(&self, enabled: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            meta.notifications = enabled && meta.binding.is_some();
            Ok(())
        })
    }

    /// The saved limits, only while notifications are on and the binding
    /// is exactly `binding`, the one a worker started with. One read.
    pub fn notify_policy(&self, binding: &BindingMeta) -> Option<NotifyPolicy> {
        let meta = self.load().ok()?;
        let paired = meta.binding.as_ref() == Some(binding);
        (meta.notifications && paired).then_some(meta.notify_policy)
    }

    /// Saves validated preferences atomically. Access is unchanged.
    pub fn set_timing(&self, timing: Timing) -> Result<(), &'static str> {
        if !timing.valid() {
            return Err("preferences out of range");
        }
        self.update(|meta| {
            meta.timing = timing;
            Ok(())
        })
    }

    pub fn set_phone_english(&self, english: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            meta.phone_english = english;
            Ok(())
        })
    }

    pub fn set_flags(
        &self,
        auto_start: Option<bool>,
        keep_awake: Option<bool>,
    ) -> Result<(), &'static str> {
        self.update(|meta| {
            if let Some(v) = auto_start {
                meta.auto_start = v && meta.binding.is_some();
            }
            if let Some(v) = keep_awake {
                meta.keep_awake = v;
            }
            Ok(())
        })
    }

    /// Everything the worker needs: the safe managed route first, then this
    /// owner's grants, all re-validated. Fails closed on any problem.
    pub fn worker_setup(&self, secrets: &dyn Secrets) -> Result<GatewaySetup, String> {
        let meta = self.load().map_err(str::to_owned)?;
        self.setup_from(&meta, secrets)
    }

    /// One settings snapshot for the whole worker start. Reading the token
    /// can wait on a Keychain prompt, so access is checked again afterwards
    /// and the start fails if the binding or permissions changed meanwhile.
    pub fn worker_start(&self, secrets: &dyn Secrets) -> Result<(Profile, GatewaySetup), String> {
        let meta = self.load().map_err(str::to_owned)?;
        let setup = self.setup_from(&meta, secrets)?;
        let now = self.load().map_err(str::to_owned)?;
        if !meta.same_access(&now) {
            return Err("settings changed while starting".into());
        }
        Ok((meta, setup))
    }

    fn setup_from(&self, meta: &Profile, secrets: &dyn Secrets) -> Result<GatewaySetup, String> {
        let b = meta.binding.clone().ok_or("not paired")?;
        let token = secrets.get(&b.bot).map_err(str::to_owned)?;
        let mut account = Account::new(b.bot.clone(), b.owner.clone(), token, String::new())
            .map_err(str::to_owned)?;
        if let Some(base) = &b.base {
            account = account.with_base(base).map_err(str::to_owned)?;
        }
        let mut routes = vec![Route {
            deliver_results: false,
            alias: SAFE_ALIAS.to_owned(),
            mode: RouteMode::Managed,
            cwd: self.chat_dir().map_err(str::to_owned)?,
            thread_id: None,
            allow_existing_permissions: false,
            allow_text_reply: true,
            label: None,
            codex_account: None,
            tools: None,
        }];
        routes.extend(meta.usable_grants().into_iter().map(|g| Route {
            deliver_results: g.returns_results(),
            alias: g.alias.clone(),
            mode: RouteMode::Existing,
            cwd: g.cwd.clone(),
            thread_id: Some(g.thread_id.clone()),
            allow_existing_permissions: true,
            allow_text_reply: g.allow_text_reply,
            label: g.label.clone(),
            codex_account: g.codex_account.clone(),
            tools: None,
        }));
        let cfg = Config {
            version: 1,
            dot_enabled: false,
            routes,
        };
        config::validate(&cfg, &config::real_canon)?;
        let projects: Vec<ProjectRoute> = meta
            .active_project_grants()
            .into_iter()
            .map(|g| ProjectRoute {
                deliver_results: g.returns_results(),
                alias: g.alias.clone(),
                project_id: g.project_id.clone(),
                root: g.root.clone(),
                name: g.name.clone(),
                label: g.label.clone(),
                allow_text_reply: g.allow_text_reply,
                codex_account: g.codex_account.clone(),
            })
            .collect();
        config::validate_projects(&cfg.routes, &projects, &config::real_canon)?;
        let mut routes = cfg.routes;
        // Added after validation: its alias is reserved and never a grant's.
        let tools = b.chat_mode().tools();
        if let Some(policy) = tools {
            routes.push(Route {
                deliver_results: false,
                alias: DEFAULT_ALIAS.to_owned(),
                mode: RouteMode::Managed,
                cwd: self.default_chat_dir().map_err(str::to_owned)?,
                thread_id: None,
                allow_existing_permissions: false,
                allow_text_reply: true,
                label: None,
                codex_account: None,
                tools: Some(policy),
            });
        }
        let status_only = meta
            .active_grants()
            .into_iter()
            .filter(|g| !g.allow_text_reply)
            .map(|g| g.thread_id.clone())
            .collect();
        Ok(GatewaySetup {
            phone_approvals: meta.approvals_on_phone(),
            results_off: meta
                .active_grants()
                .into_iter()
                .filter(|g| !g.returns_results())
                .map(|g| g.thread_id.clone())
                .collect(),
            routes,
            projects,
            status_only,
            timing: meta.timing.sanitized(),
            phone: if meta.phone_english {
                PhoneLanguage::English
            } else {
                PhoneLanguage::Chinese
            },
            dot_enabled: false,
            dot_events: None,
            dot_excerpts: meta.dot_events && meta.dot_excerpts,
            notify: None,
            access: std::sync::Arc::new(DesktopAccess {
                store: self.clone(),
                binding: b.clone(),
            }),
            default_alias: Some(
                if tools.is_some() {
                    DEFAULT_ALIAS
                } else {
                    SAFE_ALIAS
                }
                .to_owned(),
            ),
            default_since_ms: if tools.is_some() { b.chat_since_ms } else { 0 },
            mac_label: meta.mac_label.clone(),
            dispatch_paused: meta.dispatch_paused,
            account: std::sync::Arc::new(account),
            state_dir: self.dir.clone(),
        })
    }
}

#[cfg(test)]
mod tests;
