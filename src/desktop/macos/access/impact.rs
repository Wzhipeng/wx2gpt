//! What a revoke leaves behind, worked out from the saved settings only.
//!
//! Only usable grants count as access: a grant that still needs a review is
//! never counted as usable. It still restricts, though: the gateway keeps a
//! chat at status only while any active grant for it says so, reviewed or
//! not, so removing one can widen replies through a shared project.
//!
//! A project whose folder equals a chat's folder is a folder match, not
//! proof that Codex lists the chat in that project, so the sheets say "may"
//! for it and never promise access or loss.

use crate::desktop::{Grant, Profile, ProjectGrant};

/// What WeChat can still use after a revoke, besides the read-only chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Remaining {
    pub chats: usize,
    pub projects: usize,
    /// Grants waiting for a review: kept, but not usable.
    pub pending: usize,
    /// One line per remaining usable grant: `alias · kind · mode`.
    pub lines: Vec<Line>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    pub alias: String,
    pub project: Option<String>,
    pub text_replies: bool,
    /// Kept but not usable until reviewed.
    pub pending: bool,
}

impl Line {
    pub fn grant(g: &Grant) -> Line {
        Line {
            alias: g.alias.clone(),
            project: None,
            text_replies: g.allow_text_reply,
            pending: g.needs_review(),
        }
    }
}

/// What stays after removing the chat grant `chat` or the project grant
/// `project` (by alias). Every alias appears once.
pub(super) fn remaining(profile: &Profile, chat: Option<&str>, project: Option<&str>) -> Remaining {
    let mut lines: Vec<Line> = Vec::new();
    let mut push = |line: Line| {
        if !lines.iter().any(|l| l.alias == line.alias) {
            lines.push(line);
        }
    };
    let chats: Vec<&Grant> = profile
        .usable_grants()
        .into_iter()
        .filter(|g| Some(g.alias.as_str()) != chat)
        .collect();
    for g in &chats {
        push(Line::grant(g));
    }
    let projects: Vec<&ProjectGrant> = profile
        .active_project_grants()
        .into_iter()
        .filter(|p| Some(p.alias.as_str()) != project)
        .collect();
    for p in &projects {
        push(Line {
            alias: p.alias.clone(),
            project: Some(p.name.clone()),
            text_replies: p.allow_text_reply,
            pending: false,
        });
    }
    let pending = profile
        .active_grants()
        .into_iter()
        .filter(|g| g.needs_review() && Some(g.alias.as_str()) != chat)
        .count();
    Remaining {
        chats: chats.len(),
        projects: projects.len(),
        pending,
        lines,
    }
}

/// The case a chat revoke falls into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ChatRevoke {
    /// The grant still needs a review and is not used; removing it changes
    /// nothing WeChat can reach or receive.
    Unused,
    /// No shared project uses this folder: WeChat loses this chat.
    Lost,
    /// Shared projects use the same folder. If Codex lists the chat in one
    /// of them, WeChat can still reach it there, with that project's mode.
    FolderMatch(Vec<Reach>),
    /// This grant is the last status-only restriction on the chat, and a
    /// shared project in its folder allows text: replies may become text.
    /// Applies to a grant waiting for review too.
    Widens(Vec<Reach>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Reach {
    pub alias: String,
    pub name: String,
    pub text_replies: bool,
}

pub(super) fn chat_revoke(profile: &Profile, grant: &Grant) -> ChatRevoke {
    let reach: Vec<Reach> = profile
        .active_project_grants()
        .into_iter()
        .filter(|p| p.root == grant.cwd)
        .map(|p| Reach {
            alias: p.alias.clone(),
            name: p.name.clone(),
            text_replies: p.allow_text_reply,
        })
        .collect();
    // Another active status-only grant for the same chat keeps it restricted.
    let still_restricted = profile
        .active_grants()
        .into_iter()
        .any(|g| g.alias != grant.alias && g.thread_id == grant.thread_id && !g.allow_text_reply);
    let widens =
        !grant.allow_text_reply && !still_restricted && reach.iter().any(|r| r.text_replies);
    if widens {
        ChatRevoke::Widens(reach)
    } else if grant.needs_review() {
        ChatRevoke::Unused
    } else if reach.is_empty() {
        ChatRevoke::Lost
    } else {
        ChatRevoke::FolderMatch(reach)
    }
}

/// Individually shared chats in a project's folder: they keep their own
/// grant and reply mode when the project is revoked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ProjectRevoke {
    pub kept: Vec<Line>,
    /// Grants in the folder waiting for a review; not usable either way.
    pub pending: usize,
}

pub(super) fn project_revoke(profile: &Profile, project: &ProjectGrant) -> ProjectRevoke {
    let mut kept: Vec<Line> = Vec::new();
    let mut pending = 0;
    for g in profile.overlapping_grants(&project.root) {
        if g.needs_review() {
            pending += 1;
        } else if !kept.iter().any(|l| l.alias == g.alias) {
            kept.push(Line::grant(g));
        }
    }
    ProjectRevoke { kept, pending }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::BindingMeta;
    use crate::wechat::checkpoint::owner_tag;

    const ACCOUNT: &str = "acct";

    fn profile() -> Profile {
        Profile {
            binding: Some(BindingMeta {
                bot: "bot".into(),
                owner: "owner".into(),
                paired_ms: 1,
                base: None,
                chat: None,
                chat_since_ms: 0,
            }),
            ..Profile::default()
        }
    }

    fn grant(alias: &str, cwd: &str, text: bool, reviewed: bool) -> Grant {
        Grant {
            results: false,
            alias: alias.into(),
            thread_id: format!("id-{alias}"),
            cwd: cwd.into(),
            allow_text_reply: text,
            generation: 0,
            owner_tag: owner_tag("bot", "owner"),
            label: None,
            expires_ms: None,
            codex_account: reviewed.then(|| ACCOUNT.into()),
        }
    }

    fn project(alias: &str, root: &str, text: bool) -> ProjectGrant {
        ProjectGrant {
            results: false,
            alias: alias.into(),
            project_id: format!("p-{alias}"),
            root: root.into(),
            name: alias.to_uppercase(),
            allow_text_reply: text,
            generation: 0,
            owner_tag: owner_tag("bot", "owner"),
            codex_account: ACCOUNT.into(),
            label: None,
            expires_ms: None,
        }
    }

    #[test]
    fn a_chat_without_a_project_is_lost() {
        let mut p = profile();
        p.grants = vec![grant("one", "/w/a", false, true)];
        p.project_grants = vec![project("other", "/w/b", true)];
        assert_eq!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Lost);
    }

    #[test]
    fn a_folder_match_is_reported_and_widening_is_separate() {
        let mut p = profile();
        p.grants = vec![
            grant("quiet", "/w/a", false, true),
            grant("loud", "/w/a", true, true),
        ];
        p.project_grants = vec![project("site", "/w/a", true)];
        assert!(
            matches!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Widens(r) if r[0].alias == "site")
        );
        assert!(matches!(
            chat_revoke(&p, &p.grants[1]),
            ChatRevoke::FolderMatch(_)
        ));
        p.project_grants = vec![project("site", "/w/a", false)];
        assert!(matches!(
            chat_revoke(&p, &p.grants[0]),
            ChatRevoke::FolderMatch(_)
        ));
    }

    #[test]
    fn a_grant_waiting_for_review_is_not_access() {
        let mut p = profile();
        p.grants = vec![
            grant("old", "/w/a", true, false),
            grant("new", "/w/b", false, true),
        ];
        p.project_grants = vec![project("site", "/w/a", true)];
        // A text-enabled grant waiting for review restricts nothing.
        assert_eq!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Unused);
        let left = remaining(&p, Some("new"), None);
        assert_eq!((left.chats, left.projects, left.pending), (0, 1, 1));
        assert!(left.lines.iter().all(|l| l.alias != "old"));
        // Removing the pending grant leaves no pending count behind.
        assert_eq!(remaining(&p, Some("old"), None).pending, 0);
    }

    #[test]
    fn a_pending_status_only_grant_still_protects_replies() {
        let mut p = profile();
        p.grants = vec![grant("old", "/w/a", false, false)];
        p.project_grants = vec![project("site", "/w/a", true)];
        assert!(
            matches!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Widens(r) if r[0].alias == "site"),
            "removing it lets the project's text replies through"
        );
        // It is still not usable access.
        assert_eq!(remaining(&p, None, None).chats, 0);
        // A second status-only grant for the same chat keeps the restriction.
        let mut twin = grant("twin", "/w/a", false, true);
        twin.thread_id = p.grants[0].thread_id.clone();
        p.grants.push(twin);
        assert_eq!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Unused);
        // Without a text-enabled project nothing widens.
        p.grants.pop();
        p.project_grants = vec![project("site", "/w/a", false)];
        assert_eq!(chat_revoke(&p, &p.grants[0]), ChatRevoke::Unused);
    }

    #[test]
    fn remaining_lists_each_alias_once_without_the_removed_one() {
        let mut p = profile();
        p.grants = vec![
            grant("a", "/w/a", false, true),
            grant("b", "/w/b", true, true),
        ];
        p.project_grants = vec![
            project("site", "/w/a", true),
            project("docs", "/w/d", false),
        ];
        let left = remaining(&p, None, Some("site"));
        assert_eq!((left.chats, left.projects), (2, 1));
        let aliases: Vec<_> = left.lines.iter().map(|l| l.alias.as_str()).collect();
        assert_eq!(aliases, ["a", "b", "docs"]);
    }

    #[test]
    fn project_revoke_keeps_individual_grants_once() {
        let mut p = profile();
        p.grants = vec![
            grant("a", "/w/site", false, true),
            grant("old", "/w/site", true, false),
            grant("far", "/w/else", true, true),
        ];
        p.project_grants = vec![project("site", "/w/site", true)];
        let r = project_revoke(&p, &p.project_grants[0]);
        assert_eq!(r.kept.len(), 1);
        assert_eq!(r.kept[0].alias, "a");
        assert_eq!(r.pending, 1);
    }

    #[test]
    fn other_owners_and_expired_grants_never_count() {
        let mut p = profile();
        let mut foreign = grant("x", "/w/a", true, true);
        foreign.owner_tag = "someone-else".into();
        let mut expired = grant("y", "/w/a", true, true);
        expired.expires_ms = Some(1);
        p.grants = vec![foreign, expired];
        let left = remaining(&p, None, None);
        assert_eq!((left.chats, left.pending), (0, 0));
    }
}
