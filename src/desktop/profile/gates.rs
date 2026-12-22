//! Fresh checks against desktop.json for a running worker: notifications
//! and access. Turning a switch off, revoking, letting a grant expire,
//! forgetting or re-pairing takes effect on the next check, with no restart.

use sha2::{Digest, Sha256};

use crate::gateway::{Access, AccessView, GrantRef};
use crate::notify::{Gate, Policy};

use super::{BindingMeta, Profile, ProfileStore, DEFAULT_ALIAS, SAFE_ALIAS};

/// Rechecks the notification opt-in and limits before each check and
/// send, for exactly the binding the worker started with, like
/// [`DesktopAccess`]: a re-pair by the same owner, a new server or a new
/// default chat level turns it off for the old worker.
pub struct NotifyGate {
    pub store: ProfileStore,
    pub binding: BindingMeta,
}

impl Gate for NotifyGate {
    fn policy(&self) -> Option<Policy> {
        self.store.notify_policy(&self.binding).map(|p| Policy {
            hourly_cap: p.hourly_cap,
            quiet: p.quiet,
        })
    }
}

/// Rechecks a grant for exactly the binding the worker started with: the
/// same bot, owner, pairing time, server and default chat level. Any
/// change, including a re-pair by the same owner, grants nothing.
pub struct DesktopAccess {
    pub store: ProfileStore,
    pub binding: BindingMeta,
}

impl DesktopAccess {
    fn profile(&self) -> Option<Profile> {
        let meta = self.store.load().ok()?;
        (meta.binding.as_ref() == Some(&self.binding)).then_some(meta)
    }
}

/// Same alias and UUID, and the saved reply policy is not narrower. The
/// default chat with tools needs exactly the level saved now: a changed
/// or missing choice stops it at the next check.
fn allows(meta: &Profile, grant: GrantRef<'_>) -> bool {
    if grant.alias == SAFE_ALIAS && grant.id.is_none() {
        return !grant.results;
    }
    if grant.alias == DEFAULT_ALIAS {
        let saved = meta.binding.as_ref().and_then(|b| b.chat_mode().tools());
        return !grant.results && grant.id.is_some() && saved.map(|t| t.tag()) == grant.id;
    }
    meta.usable_grants().iter().any(|g| {
        g.alias == grant.alias
            && Some(g.thread_id.as_str()) == grant.id
            && (g.allow_text_reply || !grant.replies)
            && (g.returns_results() || !grant.results)
    }) || meta.active_project_grants().iter().any(|g| {
        g.alias == grant.alias
            && Some(g.project_id.as_str()) == grant.id
            && (g.allow_text_reply || !grant.replies)
            && (g.returns_results() || !grant.results)
    })
}

/// The settings of this binding as read once; none if unreadable or
/// re-paired, which grants nothing.
struct Loaded(Option<Profile>);

impl AccessView for Loaded {
    fn generation(&self, alias: &str) -> u64 {
        let Some(p) = &self.0 else { return 0 };
        if alias == DEFAULT_ALIAS {
            return p.binding.as_ref().map_or(0, |b| b.chat_since_ms);
        }
        p.grants
            .iter()
            .find(|g| g.alias == alias)
            .map(|g| g.generation)
            .or_else(|| {
                p.project_grants
                    .iter()
                    .find(|g| g.alias == alias)
                    .map(|g| g.generation)
            })
            .unwrap_or(0)
    }
    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.0.as_ref().is_some_and(|meta| allows(meta, grant))
    }
}

impl Access for DesktopAccess {
    fn pairing_epoch(&self) -> u64 {
        self.binding.paired_ms
    }
    fn pending_review(&self) -> bool {
        self.profile()
            .is_some_and(|p| p.active_grants().iter().any(|g| g.needs_review()))
    }
    fn schedules_enabled(&self) -> bool {
        self.profile().is_some_and(|p| p.schedules)
    }

    fn bound(&self) -> bool {
        self.profile().is_some()
    }

    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.profile().is_some_and(|meta| allows(&meta, grant))
    }

    /// Reads desktop.json once; expiry is still judged at each check.
    fn view(&self) -> Box<dyn AccessView + '_> {
        Box::new(Loaded(self.profile()))
    }

    fn pause(&self) -> Result<(), &'static str> {
        self.store.pause_for(&self.binding)
    }

    fn paused(&self) -> bool {
        self.profile().is_none_or(|meta| meta.dispatch_paused)
    }

    /// A digest of everything that decides access: the binding, every
    /// saved grant with its policy and end, and Dot consent. Expiry is
    /// enforced live by `granted`, so it does not change this by itself.
    /// Timing, notifications, the Mac name and pause are left out.
    fn revision(&self) -> u64 {
        let Some(meta) = self.profile() else {
            return 0;
        };
        let snapshot = (
            &self.binding,
            &meta.grants,
            &meta.project_grants,
            meta.dot_events,
            meta.dot_excerpts,
            meta.approvals_on_phone(),
        );
        let Ok(bytes) = serde_json::to_vec(&snapshot) else {
            return 0;
        };
        let digest = Sha256::digest(&bytes);
        let mut out = [0u8; 8];
        out.copy_from_slice(&digest[..8]);
        u64::from_le_bytes(out).max(1)
    }
}
