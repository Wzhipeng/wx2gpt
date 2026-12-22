//! What the gateway needs from outside, as small traits: sending to WeChat,
//! rechecking access, and running a request in Codex. Production uses the
//! WeChat client, the saved desktop profile and Codex; tests use fakes.

use std::sync::Arc;

use crate::wechat::{Attachment, Client, Delivery, UploadError};

use super::copy::Outcome;
use super::phone::Target;
use super::{Gateway, WorkGuard};

/// What happened to one file sent to WeChat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDelivery {
    /// Uploaded and sent once; WeChat's answer.
    Sent(Delivery),
    /// Uploaded, but the check right before sending failed; not sent.
    Withheld,
    /// The upload failed; nothing was sent.
    UploadFailed,
}

/// One text, or one file, to the conversation behind `context`. Never
/// retried.
pub trait Outbox: Send + Sync {
    fn push(&self, _text: &str) -> Delivery {
        Delivery::Failed
    }
    fn send(&self, context: &str, text: &str) -> Delivery;
    /// Uploads `file`, runs `still_allowed` (access is checked again after
    /// the slow upload), and only then sends it.
    fn send_file(
        &self,
        context: &str,
        file: &Attachment,
        still_allowed: &dyn Fn() -> bool,
    ) -> FileDelivery;
}

impl Outbox for Client {
    fn push(&self, text: &str) -> Delivery {
        self.send_notification(text)
    }
    fn send(&self, context: &str, text: &str) -> Delivery {
        Client::send(self, context, text)
    }

    fn send_file(
        &self,
        context: &str,
        file: &Attachment,
        still_allowed: &dyn Fn() -> bool,
    ) -> FileDelivery {
        let uploaded = match self.upload_media(file, still_allowed) {
            Ok(uploaded) => uploaded,
            Err(UploadError::Withheld) => return FileDelivery::Withheld,
            Err(UploadError::Failed(_)) => return FileDelivery::UploadFailed,
        };
        // And once more right before the message that delivers it.
        if !still_allowed() {
            return FileDelivery::Withheld;
        }
        FileDelivery::Sent(self.send_uploaded(context, file, uploaded))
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
    /// File changes or delivered files are about to come back, which needs
    /// that opt-in (and text replies) on the saved grant.
    pub results: bool,
}

impl<'a> GrantRef<'a> {
    /// The same grant, for sending a task's changes or delivered files.
    pub fn for_results(self) -> GrantRef<'a> {
        GrantRef {
            replies: true,
            results: true,
            ..self
        }
    }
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
    fn pairing_epoch(&self) -> u64 {
        self.revision()
    }
    fn pending_review(&self) -> bool {
        false
    }
    fn schedules_enabled(&self) -> bool {
        false
    }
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
    fn generation(&self, _alias: &str) -> u64 {
        0
    }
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

    /// Whether Codex still has the account, workspace or project `target`
    /// was verified with, asked fresh right before a task's results go out.
    fn same_codex_side(&self, gateway: &Gateway, target: &Target) -> bool;
}
