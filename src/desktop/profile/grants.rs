//! Bind each conversation grant to the owner of the current WeChat account.

use crate::gateway::config;
use crate::platform;
use crate::wechat::checkpoint;

use super::{Grant, Profile, ProfileStore, SAFE_ALIAS};

pub const MAX_GRANTS: usize = 16;

impl Profile {
    /// Disambiguate conversations in the same folder while staying within the alias limit.
    pub fn available_alias(&self, project: &str) -> String {
        let base = suggest_alias(project);
        let grants = self.active_grants();
        let mut alias = base.clone();
        for n in 2..=grants.len() + 1 {
            if grants.iter().all(|g| g.alias != alias) {
                break;
            }
            let suffix = format!("-{n}");
            alias = format!("{}{suffix}", &base[..base.len().min(16 - suffix.len())]);
        }
        alias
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
