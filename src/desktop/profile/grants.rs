//! Bind each conversation grant to the owner of the current WeChat account.

use crate::gateway::config;
use crate::platform;
use crate::wechat::checkpoint;

use super::{Grant, Profile, ProfileStore, ProjectGrant, SAFE_ALIAS};

pub const MAX_GRANTS: usize = 16;
pub const MAX_PROJECT_GRANTS: usize = 8;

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

    /// Project grants of the current owner (others are inert).
    pub fn active_project_grants(&self) -> Vec<&ProjectGrant> {
        let Some(b) = &self.binding else {
            return Vec::new();
        };
        let tag = checkpoint::owner_tag(&b.bot, &b.owner);
        self.project_grants
            .iter()
            .filter(|g| g.owner_tag == tag)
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

    /// Grants that belong to the current binding's owner (others are inert).
    pub fn active_grants(&self) -> Vec<&Grant> {
        let Some(b) = &self.binding else {
            return Vec::new();
        };
        let tag = checkpoint::owner_tag(&b.bot, &b.owner);
        self.grants.iter().filter(|g| g.owner_tag == tag).collect()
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
    ) -> Result<(), &'static str> {
        let mut meta = self.load()?;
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
        meta.grants.retain(|g| g.owner_tag == tag);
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
        });
        self.save(&meta)
    }

    /// Adds a project grant after validating the alias, project UUID, the
    /// single canonical root and the Codex account digest.
    pub fn add_project_grant(
        &self,
        alias: &str,
        project_id: &str,
        root: &str,
        name: &str,
        allow_text_reply: bool,
        codex_account: &str,
    ) -> Result<(), &'static str> {
        let mut meta = self.load()?;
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
        meta.grants.retain(|g| g.owner_tag == tag);
        meta.project_grants.retain(|g| g.owner_tag == tag);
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
            codex_account: codex_account.to_owned(),
        });
        self.save(&meta)
    }

    pub fn revoke_project_grant(&self, alias: &str) -> Result<(), &'static str> {
        let mut meta = self.load()?;
        let before = meta.project_grants.len();
        meta.project_grants.retain(|g| g.alias != alias);
        if meta.project_grants.len() == before {
            return Err("no such grant");
        }
        self.save(&meta)
    }

    pub fn revoke_grant(&self, alias: &str) -> Result<(), &'static str> {
        let mut meta = self.load()?;
        let before = meta.grants.len();
        meta.grants.retain(|g| g.alias != alias);
        if meta.grants.len() == before {
            return Err("no such grant");
        }
        self.save(&meta)
    }
}
