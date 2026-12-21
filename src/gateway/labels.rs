//! Short, unambiguous phone names. A grant may carry a local nickname;
//! otherwise a project shows its sanitized name and a conversation its
//! alias. Equal names get the alias appended, so two entries never read
//! the same. Route keys (aliases) never change.

use std::collections::HashMap;

use super::config::{Route, RouteMode};
use super::phone::catalog_key;
use super::phone::Target;
use super::{Gateway, ProjectRoute};

/// Display names by alias, fixed for the run.
#[derive(Debug, Default)]
pub(super) struct Names(HashMap<String, String>);

impl Names {
    pub fn new(routes: &[Route], projects: &[ProjectRoute], default_alias: Option<&str>) -> Names {
        let mut named: Vec<(String, String)> = routes
            .iter()
            .filter(|r| Some(r.alias.as_str()) != default_alias)
            .map(|r| {
                (
                    r.alias.clone(),
                    nickname(r.label.as_deref()).unwrap_or(&r.alias).to_owned(),
                )
            })
            .collect();
        named.extend(projects.iter().map(|p| {
            let name = nickname(p.label.as_deref())
                .or_else(|| nickname(Some(&p.name)))
                .unwrap_or(&p.alias);
            (p.alias.clone(), name.to_owned())
        }));
        let mut count: HashMap<String, usize> = HashMap::new();
        for (_, name) in &named {
            *count.entry(catalog_key(name)).or_insert(0) += 1;
        }
        Names(
            named
                .into_iter()
                .map(|(alias, name)| {
                    let shown = if count.get(&catalog_key(&name)).copied().unwrap_or(0) > 1
                        && name != alias
                    {
                        format!("{name} ({alias})")
                    } else {
                        name
                    };
                    (alias, shown)
                })
                .collect(),
        )
    }

    pub fn get(&self, alias: &str) -> Option<&str> {
        self.0.get(alias).map(String::as_str)
    }
}

fn nickname(label: Option<&str>) -> Option<&str> {
    label.map(str::trim).filter(|l| !l.is_empty())
}

impl Gateway {
    /// On the desktop (which has a default chat) the text-only managed chat
    /// is the safe chat and the chat with tools is the default chat,
    /// wherever plain text goes.
    pub(super) fn route_label(&self, alias: &str) -> String {
        if self.default_alias.is_some() {
            let managed = self
                .slot(alias)
                .filter(|s| s.config.mode == RouteMode::Managed)
                .map(|s| s.config.tools.is_some());
            match managed {
                Some(true) => return self.t("默认聊天", "Default chat").to_owned(),
                Some(false) => return self.t("安全聊天", "Safe chat").to_owned(),
                None => {}
            }
        }
        self.names.get(alias).unwrap_or(alias).to_owned()
    }

    pub(super) fn project_label(&self, alias: &str) -> String {
        self.names.get(alias).unwrap_or(alias).to_owned()
    }

    /// "商城 · 支付异常", "安全聊天" or "小点 · 发布提醒".
    pub(super) fn target_label(&self, target: &Target) -> String {
        match target {
            Target::Route(alias) => self.route_label(alias),
            Target::Thread(t) => format!("{} · {}", self.project_label(&t.project), t.title),
            Target::Topic(topic) => format!("{} · {}", self.t("小点", "Dot"), topic.title),
        }
    }

    /// The default destination's label, if there is one.
    pub(super) fn default_label(&self) -> Option<String> {
        self.default_alias.as_deref().map(|d| self.route_label(d))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::config::RouteMode;

    fn route(alias: &str, label: Option<&str>) -> Route {
        Route {
            deliver_results: false,
            alias: alias.into(),
            mode: RouteMode::Existing,
            cwd: "/tmp".into(),
            thread_id: None,
            allow_existing_permissions: true,
            allow_text_reply: true,
            label: label.map(str::to_owned),
            codex_account: None,
            tools: None,
        }
    }

    fn project(alias: &str, name: &str, label: Option<&str>) -> ProjectRoute {
        ProjectRoute {
            deliver_results: false,
            alias: alias.into(),
            project_id: String::new(),
            root: String::new(),
            name: name.into(),
            label: label.map(str::to_owned),
            allow_text_reply: true,
            codex_account: String::new(),
        }
    }

    #[test]
    fn nicknames_names_and_collisions() {
        let names = Names::new(
            &[
                route("safe", None),
                route("report", Some("昨日报表")),
                route("ops", None),
            ],
            &[
                project("shop", "商城", None),
                project("shop2", "商城", None),
                project("data", "data-platform", Some("数据平台")),
            ],
            Some("safe"),
        );
        assert_eq!(names.get("report"), Some("昨日报表"));
        assert_eq!(names.get("ops"), Some("ops"));
        assert_eq!(names.get("shop"), Some("商城 (shop)"));
        assert_eq!(names.get("shop2"), Some("商城 (shop2)"));
        assert_eq!(names.get("data"), Some("数据平台"));
        assert_eq!(names.get("safe"), None);
    }
}
