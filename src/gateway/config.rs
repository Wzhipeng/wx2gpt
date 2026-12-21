//! Operator-owned runtime configuration (`DIR/config.json`).

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::platform::{self, private_fs};

pub const CONFIG_NAME: &str = "config.json";
const MAX_CONFIG: u64 = 64 << 10;
const MAX_ROUTES: usize = 32;
const MAX_ALIAS: usize = 16;

pub const EMPTY_CONFIG: &str =
    "{\n  \"version\": 1,\n  \"dot_enabled\": false,\n  \"routes\": []\n}\n";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RouteMode {
    Existing,
    Managed,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub alias: String,
    pub mode: RouteMode,
    pub cwd: String,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub allow_existing_permissions: bool,
    #[serde(default)]
    pub allow_text_reply: bool,
    /// Optional short nickname shown on the phone instead of the alias.
    #[serde(default)]
    pub label: Option<String>,
    /// Desktop grants: the salted Codex account and workspace the chat was
    /// granted under, checked again at every use. The CLI leaves it unset.
    #[serde(skip)]
    pub codex_account: Option<String>,
    /// Desktop default chat only: a managed chat that may use tools at this
    /// level. Never read from a config file, so the CLI cannot set it.
    #[serde(skip)]
    pub tools: Option<crate::codex::ToolPolicy>,
    /// Desktop grants only: the owner opted in on the Mac to getting this
    /// chat's file changes and delivered files. Never read from a config
    /// file; rechecked against the saved grant before anything is sent.
    #[serde(skip)]
    pub deliver_results: bool,
}

pub const MAX_LABEL_CHARS: usize = 16;

/// A short local nickname: one line of plain text without paths, IDs or
/// secrets, at most 16 characters.
pub fn valid_label(label: &str) -> bool {
    let n = label.chars().count();
    (1..=MAX_LABEL_CHARS).contains(&n)
        && label.trim() == label
        && !label.starts_with('/')
        && crate::redaction::label_is_clean(label)
}

impl Route {
    pub(crate) fn grant(&self) -> super::GrantRef<'_> {
        super::GrantRef {
            results: false,
            alias: &self.alias,
            // A tools chat is checked against the saved level by name.
            id: self.thread_id.as_deref().or(self.tools.map(|t| t.tag())),
            replies: self.allow_text_reply,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    #[serde(default)]
    pub dot_enabled: bool,
    pub routes: Vec<Route>,
}

pub fn valid_alias(alias: &str) -> bool {
    let mut bytes = alias.bytes();
    alias.len() <= MAX_ALIAS
        && bytes.next().is_some_and(|b| b.is_ascii_lowercase())
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn parse(bytes: &[u8]) -> Result<Config, String> {
    serde_json::from_slice(bytes)
        .map_err(|_| "config.json has an invalid shape or unknown keys".to_owned())
}

/// Semantic validation. `canon` returns the canonical path of an existing directory.
pub fn validate(cfg: &Config, canon: &dyn Fn(&str) -> Option<String>) -> Result<(), String> {
    if cfg.version != 1 {
        return Err("config version must be 1".into());
    }
    if cfg.routes.len() > MAX_ROUTES {
        return Err(format!("at most {MAX_ROUTES} routes"));
    }
    let mut aliases = HashSet::new();
    let mut threads = HashSet::new();
    for (i, r) in cfg.routes.iter().enumerate() {
        if !valid_alias(&r.alias) {
            return Err(format!(
                "route #{}: alias must be 1-{MAX_ALIAS} chars [a-z0-9_-], starting with a letter",
                i + 1
            ));
        }
        let a = &r.alias;
        if !aliases.insert(a.clone()) {
            return Err(format!("route {a}: duplicate alias"));
        }
        if r.label.as_deref().is_some_and(|l| !valid_label(l)) {
            return Err(format!(
                "route {a}: label must be 1-{MAX_LABEL_CHARS} plain characters without paths or IDs"
            ));
        }
        if !r.cwd.starts_with('/') || canon(&r.cwd).as_deref() != Some(r.cwd.as_str()) {
            return Err(format!(
                "route {a}: cwd must be an existing absolute canonical directory"
            ));
        }
        match r.mode {
            RouteMode::Existing => {
                let Some(t) = r
                    .thread_id
                    .as_deref()
                    .filter(|t| platform::canonical_uuid(t))
                else {
                    return Err(format!(
                        "route {a}: existing mode needs a lowercase canonical thread_id"
                    ));
                };
                if !threads.insert(t.to_owned()) {
                    return Err(format!("route {a}: duplicate thread_id"));
                }
                if !r.allow_existing_permissions {
                    return Err(format!(
                        "route {a}: existing mode runs with that conversation's own permissions; set allow_existing_permissions to true to opt in"
                    ));
                }
            }
            RouteMode::Managed => {
                if r.thread_id.is_some() || r.allow_existing_permissions {
                    return Err(format!(
                        "route {a}: managed mode takes no thread_id and no allow_existing_permissions"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Codex account digests are 32 lowercase hex characters.
pub fn account_tag_ok(tag: &str) -> bool {
    tag.len() == 32
        && tag
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Desktop project grants: unique aliases (also against routes), canonical
/// UUIDs and existing canonical roots. A moved project fails closed.
pub fn validate_projects(
    routes: &[Route],
    projects: &[super::ProjectRoute],
    canon: &dyn Fn(&str) -> Option<String>,
) -> Result<(), String> {
    let mut aliases: HashSet<&str> = routes.iter().map(|r| r.alias.as_str()).collect();
    let mut ids = HashSet::new();
    for p in projects {
        let a = &p.alias;
        if !valid_alias(a) || !aliases.insert(a) {
            return Err(format!("project {a}: invalid or duplicate alias"));
        }
        if !platform::canonical_uuid(&p.project_id) || !ids.insert(&p.project_id) {
            return Err(format!("project {a}: invalid or duplicate project id"));
        }
        if !account_tag_ok(&p.codex_account) {
            return Err(format!("project {a}: invalid Codex account"));
        }
        if !p.root.starts_with('/') || canon(&p.root).as_deref() != Some(p.root.as_str()) {
            return Err(format!(
                "project {a}: cwd must be an existing absolute canonical directory"
            ));
        }
    }
    Ok(())
}

/// Canonical path of an existing directory.
pub fn real_canon(path: &str) -> Option<String> {
    let c = fs::canonicalize(path).ok()?;
    if !fs::metadata(&c).ok()?.is_dir() {
        return None;
    }
    c.to_str().map(str::to_owned)
}

pub fn load(dir: &Path) -> Result<Config, String> {
    private_fs::check_private_dir(dir).map_err(|e| format!("config dir: {e}"))?;
    let bytes = private_fs::read_private(&dir.join(CONFIG_NAME), MAX_CONFIG)
        .map_err(|e| format!("config.json: {e}"))?;
    let cfg = parse(&bytes)?;
    validate(&cfg, &real_canon)?;
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T1: &str = "11111111-1111-4111-8111-111111111111";
    const T2: &str = "22222222-2222-4222-8222-222222222222";

    fn canon(p: &str) -> Option<String> {
        ["/work/a", "/work/b"].contains(&p).then(|| p.to_owned())
    }

    fn check(json: &str) -> Result<(), String> {
        validate(&parse(json.as_bytes())?, &canon)
    }

    #[test]
    fn accepts_valid_config() {
        assert!(check(EMPTY_CONFIG).is_ok());
        let ok = format!(
            r#"{{"version":1,"dot_enabled":true,"routes":[
              {{"alias":"web","mode":"managed","cwd":"/work/a"}},
              {{"alias":"main-2","mode":"existing","cwd":"/work/b","thread_id":"{T1}","allow_existing_permissions":true,"allow_text_reply":true}}
            ]}}"#
        );
        let cfg = parse(ok.as_bytes()).unwrap();
        assert!(validate(&cfg, &canon).is_ok());
        assert!(!cfg.routes[0].allow_text_reply);
    }

    #[test]
    fn rejects_bad_configs() {
        let bad = [
            r#"{"version":1,"routes":[],"extra":1}"#.to_owned(),
            r#"{"version":2,"routes":[]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"managed","cwd":"/work/a","x":1}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"Web","mode":"managed","cwd":"/work/a"}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"1web","mode":"managed","cwd":"/work/a"}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"managed","cwd":"/work/../work/a"}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"managed","cwd":"work/a"}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"other","cwd":"/work/a"}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"managed","cwd":"/work/a"},{"alias":"web","mode":"managed","cwd":"/work/b"}]}"#.to_owned(),
            format!(r#"{{"version":1,"routes":[{{"alias":"web","mode":"managed","cwd":"/work/a","thread_id":"{T1}"}}]}}"#),
            format!(r#"{{"version":1,"routes":[{{"alias":"web","mode":"existing","cwd":"/work/a","thread_id":"{T1}"}}]}}"#),
            r#"{"version":1,"routes":[{"alias":"web","mode":"existing","cwd":"/work/a","allow_existing_permissions":true}]}"#.to_owned(),
            r#"{"version":1,"routes":[{"alias":"web","mode":"existing","cwd":"/work/a","thread_id":"11111111-1111-4111-8111-11111111111A","allow_existing_permissions":true}]}"#.to_owned(),
            format!(
                r#"{{"version":1,"routes":[
                  {{"alias":"a","mode":"existing","cwd":"/work/a","thread_id":"{T2}","allow_existing_permissions":true}},
                  {{"alias":"b","mode":"existing","cwd":"/work/b","thread_id":"{T2}","allow_existing_permissions":true}}]}}"#
            ),
        ];
        for json in bad {
            assert!(check(&json).is_err(), "{json}");
        }
    }
}
