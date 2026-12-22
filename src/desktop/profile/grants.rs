//! Bind each conversation grant to the owner of the current WeChat account.

use crate::gateway::config;
use crate::platform;
use crate::wechat::checkpoint;

use super::{ChatMode, Grant, Profile, ProfileStore, ProjectGrant, ReplyLevel, SAFE_ALIAS};

pub const MAX_GRANTS: usize = 16;
pub const MAX_PROJECT_GRANTS: usize = 8;
pub use config::valid_label;

/// A Codex project as listed for sharing.
#[derive(Debug, Clone, Copy)]
pub struct NewProject<'a> {
    pub id: &'a str,
    pub root: &'a str,
    pub name: &'a str,
    /// Salted digest of the Codex user and workspace.
    pub codex_account: &'a str,
}

/// How long a new grant lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Expiry {
    #[default]
    Never,
    Day,
    Week,
    Month,
}

impl Expiry {
    pub const ALL: [Expiry; 4] = [Expiry::Never, Expiry::Day, Expiry::Week, Expiry::Month];

    /// The end in Unix ms, counted from `now_ms`.
    pub fn until(self, now_ms: u64) -> Option<u64> {
        let days = match self {
            Expiry::Never => return None,
            Expiry::Day => 1,
            Expiry::Week => 7,
            Expiry::Month => 30,
        };
        Some(now_ms + days * 24 * 3600 * 1000)
    }
}

/// Optional nickname and end of a new grant.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrantOptions {
    pub label: Option<String>,
    pub expires_ms: Option<u64>,
}

impl GrantOptions {
    fn checked(&self) -> Result<(Option<String>, Option<u64>), &'static str> {
        let label = self
            .label
            .as_deref()
            .map(str::trim)
            .filter(|l| !l.is_empty());
        if label.is_some_and(|l| !valid_label(l)) {
            return Err("nickname must be 1-16 plain characters without paths or IDs");
        }
        if self.expires_ms.is_some_and(|ms| ms <= platform::now_ms()) {
            return Err("the end of the grant must be in the future");
        }
        Ok((label.map(str::to_owned), self.expires_ms))
    }
}

/// Not expired at `now_ms`.
fn live(expires_ms: Option<u64>, now_ms: u64) -> bool {
    expires_ms.is_none_or(|end| now_ms < end)
}

impl Profile {
    /// Disambiguate conversations in the same folder while staying within the alias limit.
    pub fn available_alias(&self, project: &str) -> String {
        let base = suggest_alias(project);
        let taken = self.taken_aliases();
        let mut alias = base.clone();
        for n in 2..=taken.len() + 1 {
            if !taken.contains(&alias.as_str()) {
                break;
            }
            let suffix = format!("-{n}");
            alias = format!("{}{suffix}", &base[..base.len().min(16 - suffix.len())]);
        }
        alias
    }

    /// Aliases already used by this owner's conversation and project grants.
    pub fn taken_aliases(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .active_grants()
            .into_iter()
            .map(|g| g.alias.as_str())
            .collect();
        out.extend(
            self.active_project_grants()
                .into_iter()
                .map(|g| g.alias.as_str()),
        );
        out
    }

    /// Unexpired project grants of the current owner (others are inert).
    pub fn active_project_grants(&self) -> Vec<&ProjectGrant> {
        let Some(b) = &self.binding else {
            return Vec::new();
        };
        let tag = checkpoint::owner_tag(&b.bot, &b.owner);
        let now = platform::now_ms();
        self.project_grants
            .iter()
            .filter(|g| g.owner_tag == tag && live(g.expires_ms, now))
            .collect()
    }

    /// Individual grants whose folder is this project root. Their own reply
    /// mode always applies, even when the project grant allows more.
    pub fn overlapping_grants(&self, root: &str) -> Vec<&Grant> {
        self.active_grants()
            .into_iter()
            .filter(|g| g.cwd == root)
            .collect()
    }

    /// Active grants tied to a Codex account: the ones a worker may use.
    pub fn usable_grants(&self) -> Vec<&Grant> {
        self.active_grants()
            .into_iter()
            .filter(|g| !g.needs_review())
            .collect()
    }

    /// Unexpired grants of the current binding's owner (others are inert),
    /// including ones that still need a review.
    pub fn active_grants(&self) -> Vec<&Grant> {
        let Some(b) = &self.binding else {
            return Vec::new();
        };
        let tag = checkpoint::owner_tag(&b.bot, &b.owner);
        let now = platform::now_ms();
        self.grants
            .iter()
            .filter(|g| g.owner_tag == tag && live(g.expires_ms, now))
            .collect()
    }
}

/// A default alias from a project folder name: lowercase `[a-z0-9-]`,
/// starting with a letter, at most 16 chars, never "safe".
pub fn suggest_alias(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .skip_while(|c| !c.is_ascii_lowercase())
        .take(16)
        .collect();
    while s.ends_with('-') {
        s.pop();
    }
    if s.is_empty() || s == SAFE_ALIAS {
        "project".to_owned()
    } else {
        s
    }
}

impl ProfileStore {
    /// Adds a grant for the current owner after validating alias, id and cwd.
    /// Call only while the worker is stopped.
    pub fn add_grant(
        &self,
        alias: &str,
        thread_id: &str,
        cwd: &str,
        allow_text_reply: bool,
        options: &GrantOptions,
        codex_account: &str,
    ) -> Result<(), &'static str> {
        let (label, expires_ms) = options.checked()?;
        if !config::account_tag_ok(codex_account) {
            return Err("Codex account unavailable");
        }
        self.update(|meta| {
            let b = meta.binding.clone().ok_or("pair WeChat first")?;
            if !config::valid_alias(alias) || alias == SAFE_ALIAS {
                return Err(
                    "alias must be 1-16 chars [a-z0-9_-], start with a letter, and not be \"safe\"",
                );
            }
            if !platform::canonical_uuid(thread_id) {
                return Err("invalid conversation id");
            }
            if config::real_canon(cwd).as_deref() != Some(cwd) {
                return Err("conversation directory is missing or not canonical");
            }
            let tag = checkpoint::owner_tag(&b.bot, &b.owner);
            // Expired grants are dropped here, so the conversation can be granted again.
            let now = platform::now_ms();
            meta.grants
                .retain(|g| g.owner_tag == tag && live(g.expires_ms, now));
            if meta
                .grants
                .iter()
                .any(|g| g.alias == alias || g.thread_id == thread_id)
                || meta
                    .active_project_grants()
                    .iter()
                    .any(|g| g.alias == alias)
            {
                return Err("alias or conversation already granted");
            }
            if meta.grants.len() >= MAX_GRANTS {
                return Err("too many grants");
            }
            meta.grants.push(Grant {
                alias: alias.to_owned(),
                thread_id: thread_id.to_owned(),
                cwd: cwd.to_owned(),
                allow_text_reply,
                owner_tag: tag,
                generation: u64::from_le_bytes(crate::platform::random()?).max(1),
                label,
                expires_ms,
                codex_account: Some(codex_account.to_owned()),
                // Opted in separately, after the grant exists.
                results: false,
            });
            Ok(())
        })
    }

    /// Adds a project grant after validating the alias, project UUID, the
    /// single canonical root and the Codex account digest.
    pub fn add_project_grant(
        &self,
        alias: &str,
        project: &NewProject<'_>,
        allow_text_reply: bool,
        options: &GrantOptions,
    ) -> Result<(), &'static str> {
        let NewProject {
            id: project_id,
            root,
            name,
            codex_account,
        } = *project;
        let (label, expires_ms) = options.checked()?;
        self.update(|meta| {
            let b = meta.binding.clone().ok_or("pair WeChat first")?;
            if !config::valid_alias(alias) || alias == SAFE_ALIAS {
                return Err(
                    "alias must be 1-16 chars [a-z0-9_-], start with a letter, and not be \"safe\"",
                );
            }
            if !platform::canonical_uuid(project_id) {
                return Err("invalid project id");
            }
            if config::real_canon(root).as_deref() != Some(root) {
                return Err("project folder is missing or not canonical");
            }
            if !config::account_tag_ok(codex_account) {
                return Err("Codex account unavailable");
            }
            let tag = checkpoint::owner_tag(&b.bot, &b.owner);
            // Expired grants are dropped here, so the conversation can be granted again.
            let now = platform::now_ms();
            meta.grants
                .retain(|g| g.owner_tag == tag && live(g.expires_ms, now));
            meta.project_grants
                .retain(|g| g.owner_tag == tag && live(g.expires_ms, now));
            if meta.taken_aliases().contains(&alias)
                || meta
                    .project_grants
                    .iter()
                    .any(|g| g.project_id == project_id || g.root == root)
            {
                return Err("alias or project already granted");
            }
            if meta.project_grants.len() >= MAX_PROJECT_GRANTS {
                return Err("too many project grants");
            }
            meta.project_grants.push(ProjectGrant {
                alias: alias.to_owned(),
                project_id: project_id.to_owned(),
                root: root.to_owned(),
                name: crate::redaction::terminal_safe(name, 40),
                allow_text_reply,
                owner_tag: tag,
                generation: u64::from_le_bytes(crate::platform::random()?).max(1),
                codex_account: codex_account.to_owned(),
                label,
                expires_ms,
                results: false,
            });
            Ok(())
        })
    }

    pub fn revoke_project_grant(&self, alias: &str) -> Result<(), &'static str> {
        self.update(|meta| {
            let before = meta.project_grants.len();
            meta.project_grants.retain(|g| g.alias != alias);
            if meta.project_grants.len() == before {
                return Err("no such grant");
            }
            Ok(())
        })
    }

    /// Confirms a grant saved before 0.9.1 for the Codex account it was
    /// just checked under. Only the exact record that was reviewed changes
    /// (owner, alias, conversation, folder, reply mode, nickname and end all
    /// equal, still live and waiting); its terms stay as they were.
    pub fn confirm_grant(&self, reviewed: &Grant, codex_account: &str) -> Result<(), &'static str> {
        if !config::account_tag_ok(codex_account) || !reviewed.needs_review() {
            return Err("Codex account unavailable");
        }
        self.update(|meta| {
            let live = meta.active_grants().into_iter().any(|g| g == reviewed);
            let grant = meta
                .grants
                .iter_mut()
                .find(|g| *g == reviewed)
                .filter(|_| live)
                .ok_or("access changed")?;
            grant.codex_account = Some(codex_account.to_owned());
            Ok(())
        })
    }

    /// Sets what WeChat gets back from one conversation. Only the exact
    /// record that was reviewed changes: every field equal to `reviewed`,
    /// still live, under the current pairing, checked under the settings
    /// lock. A revoke, a new grant reusing the alias or any other change in
    /// between refuses. A grant waiting for a review keeps its terms.
    pub fn set_grant_replies(
        &self,
        reviewed: &Grant,
        level: ReplyLevel,
    ) -> Result<(), &'static str> {
        if reviewed.needs_review() {
            return Err("review this chat first");
        }
        self.update(|meta| {
            let live = meta.active_grants().into_iter().any(|g| g == reviewed);
            let grant = meta
                .grants
                .iter_mut()
                .find(|g| *g == reviewed)
                .filter(|_| live)
                .ok_or("access changed")?;
            grant.allow_text_reply = level.text_replies();
            grant.results = level.results();
            Ok(())
        })
    }

    /// The same for a shared project: exactly the reviewed record. Chats
    /// with their own narrower grant stay as narrow.
    pub fn set_project_replies(
        &self,
        reviewed: &ProjectGrant,
        level: ReplyLevel,
    ) -> Result<(), &'static str> {
        self.update(|meta| {
            let live = meta
                .active_project_grants()
                .into_iter()
                .any(|g| g == reviewed);
            let grant = meta
                .project_grants
                .iter_mut()
                .find(|g| *g == reviewed)
                .filter(|_| live)
                .ok_or("access changed")?;
            grant.allow_text_reply = level.text_replies();
            grant.results = level.results();
            Ok(())
        })
    }

    /// Phone approvals for the default chat in Follow Codex.
    pub fn set_phone_approvals(&self, on: bool) -> Result<(), &'static str> {
        self.update(|meta| {
            if on
                && !meta
                    .binding
                    .as_ref()
                    .is_some_and(|b| b.chat_mode() == ChatMode::FollowCodex)
            {
                return Err("only when the default chat follows Codex");
            }
            meta.phone_approvals = on;
            Ok(())
        })
    }

    pub fn revoke_grant(&self, alias: &str) -> Result<(), &'static str> {
        self.update(|meta| {
            let before = meta.grants.len();
            meta.grants.retain(|g| g.alias != alias);
            if meta.grants.len() == before {
                return Err("no such grant");
            }
            Ok(())
        })
    }
}
