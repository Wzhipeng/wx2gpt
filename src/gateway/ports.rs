//! What the gateway needs from outside, as small traits: sending to WeChat,
//! rechecking access, and running a request in Codex. Production uses the
//! WeChat client, the saved desktop profile and Codex; tests use fakes.

use std::sync::Arc;

use crate::wechat::{Client, Delivery};

use super::copy::Outcome;
use super::phone::Target;
use super::{Gateway, WorkGuard};

/// One text to the conversation behind `context`. Never retried.
pub trait Outbox: Send + Sync {
    fn send(&self, context: &str, text: &str) -> Delivery;
}

impl Outbox for Client {
    fn send(&self, context: &str, text: &str) -> Delivery {
        Client::send(self, context, text)
    }
}

/// A grant as the gateway uses it: alias, the conversation or project UUID
/// it was given for (`None` for the safe chat), and whether answer text may
/// come back. A saved grant must still allow at least this much.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GrantRef<'a> {
    pub alias: &'a str,
    pub id: Option<&'a str>,
    pub replies: bool,
}

/// Fresh access checks against the saved settings, at dispatch and before
/// each outbound result. A revoked or expired grant fails immediately.
pub trait Access: Send + Sync {
    /// The binding this run started with is still the saved one.
    fn bound(&self) -> bool;
    fn granted(&self, grant: GrantRef<'_>) -> bool;
    /// Changes whenever grants, binding or expiry change, so a menu issued
    /// under older access can be refused.
    fn revision(&self) -> u64;
    /// Saves a pause from the phone durably, before the phone is told.
    fn pause(&self) -> Result<(), &'static str>;
    /// Whether the saved settings still hold a pause. Unreadable settings
    /// count as paused.
    fn paused(&self) -> bool;
    /// One read of the saved access for checking the many entries of one
    /// list or menu. Only for display: every write still checks fresh.
    fn view(&self) -> Box<dyn AccessView + '_>;
}

/// Saved access as read once, answering `Access::granted` for it.
pub trait AccessView {
    fn granted(&self, grant: GrantRef<'_>) -> bool;
}

/// A view that asks `Access` each time, for implementations whose checks
/// cost nothing.
pub struct LiveView<'a>(pub &'a dyn Access);

impl AccessView for LiveView<'_> {
    fn granted(&self, grant: GrantRef<'_>) -> bool {
        self.0.granted(grant)
    }
}

/// Static configuration (the CLI): what was loaded is what is granted.
pub struct Configured;

impl Access for Configured {
    fn bound(&self) -> bool {
        true
    }

    fn granted(&self, _: GrantRef<'_>) -> bool {
        true
    }

    fn revision(&self) -> u64 {
        0
    }

    /// The CLI keeps a pause in memory for the run, as before.
    fn pause(&self) -> Result<(), &'static str> {
        Ok(())
    }

    fn paused(&self) -> bool {
        false
    }

    fn view(&self) -> Box<dyn AccessView + '_> {
        Box::new(LiveView(self))
    }
}

/// One request for Codex, already admitted.
pub(super) struct Job {
    pub target: Target,
    pub text: String,
    pub context: String,
}

/// Runs one admitted request and reports how it ended. Progress notices
/// go through the gateway; the final result is sent by the caller.
pub(super) trait Runner: Send + Sync {
    fn run(&self, gateway: &Arc<Gateway>, job: &Job, work: &WorkGuard) -> Outcome;
}
