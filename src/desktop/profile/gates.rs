//! Fresh checks against desktop.json for a running worker: notifications
//! and access. Turning a switch off, revoking, letting a grant expire,
//! forgetting or re-pairing takes effect on the next check, with no restart.

use sha2::{Digest, Sha256};

use crate::gateway::{Access, AccessView, GrantRef};
use crate::notify::{Gate, Policy};

use super::{Profile, ProfileStore, SAFE_ALIAS};

/// Rechecks the notification opt-in and limits before each notification.
pub struct NotifyGate {
    pub store: ProfileStore,
    pub bot: String,
    pub owner: String,
}

impl Gate for NotifyGate {
    fn policy(&self) -> Option<Policy> {
        self.store
            .notify_policy(&self.bot, &self.owner)
            .map(|p| Policy {
                hourly_cap: p.hourly_cap,
                quiet: p.quiet,
            })
    }
}

/// Rechecks a grant for exactly the binding the worker started with.
pub struct DesktopAccess {
    pub store: ProfileStore,
    pub bot: String,
    pub owner: String,
}

impl DesktopAccess {
    fn profile(&self) -> Option<Profile> {
        let meta = self.store.load().ok()?;
        meta.binding
            .as_ref()
            .is_some_and(|b| b.bot == self.bot && b.owner == self.owner)
            .then_some(meta)
    }
}

/// Same alias and UUID, and the saved reply policy is not narrower.
fn allows(meta: &Profile, grant: GrantRef<'_>) -> bool {
    if grant.alias == SAFE_ALIAS && grant.id.is_none() {
        return true;
    }
    meta.usable_grants().iter().any(|g| {
        g.alias == grant.alias
            && Some(g.thread_id.as_str()) == grant.id
            && (g.allow_text_reply || !grant.replies)
    }) || meta.active_project_grants().iter().any(|g| {
        g.alias == grant.alias
            && Some(g.project_id.as_str()) == grant.id
            && (g.allow_text_reply || !grant.replies)
    })
}

/// The settings of this binding as read once; none if unreadable or
/// re-paired, which grants nothing.
struct Loaded(Option<Profile>);

impl AccessView for Loaded {
    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.0.as_ref().is_some_and(|meta| allows(meta, grant))
    }
}

impl Access for DesktopAccess {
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
        self.store.pause_for(&self.bot, &self.owner)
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
            &self.bot,
            &self.owner,
            &meta.grants,
            &meta.project_grants,
            meta.dot_events,
            meta.dot_excerpts,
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
