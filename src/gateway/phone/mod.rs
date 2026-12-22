//! The phone side of the gateway: words, navigation state and the replies
//! that steer it. Everything lives in memory and is bound to stable IDs,
//! never to positions in a live list.
//!
//! - `intent`: whole-message words.
//! - `state`: what is pending, where plain text goes, and its timers.
//! - `numbering`: menu numbers that never repeat across overlapping menus.
//! - `catalog`: search over granted, sanitized names.
//! - `views`: labels and the text of menus, status and help.
//! - `words`: what each phone word does.
//! - `nav`: choosing, cancelling and leaving destinations.
//! - `lists`: menus, favorites, search and paging.
//! - `forms`, `edits`: one-message inputs, new conversations and titles.
//! - `reports`: tasks and the daily summary.

mod catalog;
mod edits;
mod forms;
mod intent;
mod lists;
mod nav;
mod numbering;
mod reports;
mod stamp;
mod state;
#[cfg(test)]
mod tests;
mod views;
mod words;

#[cfg(test)]
pub(super) use catalog::base_title;
pub(super) use catalog::normalize as catalog_key;
pub(super) use intent::{code_like, parse, Intent, Malformed};
pub(super) use nav::LoadingGuard;
pub(super) use stamp::Stamp;
pub(super) use state::{
    ChoiceError, Ended, Idle, Input, Listing, Older, PhoneState, PinError, Plain, Resume, Snapshot,
    Waits, Where, Why,
};

/// Conversations in one window of a project listing (a window may run up
/// to one Codex page longer, so it can continue exactly where it stopped).
pub(super) const MAX_SNAPSHOT: usize = 200;
/// Conversations of one project reachable by paging; older ones are found
/// by name.
pub(super) const MAX_LISTED: usize = 2000;

/// A conversation inside a granted project, identified by its UUID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ThreadRef {
    pub project: String,
    pub thread_id: String,
    pub title: String,
}

/// A remembered Dot message, as shown in the inbox.
pub(super) use crate::dot::events::Excerpt as Topic;

/// A destination for ordinary text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    /// A configured route: the safe chat or an individually granted one.
    Route(String),
    Thread(ThreadRef),
    /// Follow-up questions to Dot about one remembered message.
    Topic(Topic),
}

/// One numbered line of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Item {
    Target(Target),
    /// Opens the project's conversation list.
    Project(String),
    /// Asks for one text for Dot.
    DotPrompt,
    Task(u64),
    Topic(Topic),
}

/// What a numbered menu is for. It decides what a chosen item does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Purpose {
    /// Choose where plain text goes from now on.
    Switch,
    /// Choose where only the next message goes.
    Once,
    /// A short message right after a late result was not sent: choose where
    /// the next message goes, once. The text itself is never kept.
    Hold,
    /// Read-only: task details.
    Tasks,
    /// Read-only: Dot messages remembered today.
    DotInbox,
}

impl Purpose {
    /// Read-only lists never hold back ordinary text.
    pub fn read_only(&self) -> bool {
        matches!(self, Purpose::Tasks | Purpose::DotInbox)
    }
}

/// A one-message input the phone is waiting for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Form {
    /// The next text starts a new conversation in this project.
    FirstPrompt(String),
    /// The next text is the proposed title.
    Rename(ThreadRef),
    /// Waiting for "确认".
    ConfirmRename(ThreadRef, String),
    /// The next text goes to Dot.
    DotText,
    /// The next text goes to this target once.
    Once(Target),
    /// A Dot message is shown; "追问" starts follow-ups.
    Preview(Topic),
}

impl Form {
    /// Whether ordinary text is consumed by this form.
    pub fn takes_text(&self) -> bool {
        !matches!(self, Form::Preview(_))
    }
}
