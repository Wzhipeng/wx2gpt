//! The review and revoke sheets of the access flows. Copy is short: the
//! title names the target, one callout states the risk, facts appear once.
//! The full folder path is shown so equal names can be told apart, and the
//! remaining access is a count with the list folded away. Nothing here
//! changes settings.

use super::grant_options::id_tail;
use super::impact::{ChatRevoke, Line, ProjectRevoke, Reach, Remaining};
use super::picker::{reply_mode, Terms};
use crate::desktop::macos::localization::{english, say};
use crate::desktop::macos::sheet::{Intent, Sheet, Tone};
use crate::desktop::{Grant, ProjectGrant};
use crate::redaction;

pub(super) use crate::desktop::macos::sheet::reconnect_note;

/// Fills the first `{}` of a localized template.
pub(super) fn fill(template: &str, value: &str) -> String {
    template.replacen("{}", value, 1)
}

/// The complete path, for checking before approval: invisible and control
/// characters are removed, nothing is cut.
fn full_path(root: &str) -> String {
    redaction::terminal_safe(root, usize::MAX)
}

/// The end of the ID, which tells equal names apart.
fn subtitle(id: &str) -> String {
    format!("ID {}", id_tail(id))
}

fn folder_fact(sheet: Sheet, root: &str) -> Sheet {
    sheet.exact(say("Folder", "文件夹"), full_path(root))
}

/// What the reply level adds to the permissions warning: answers may carry
/// private data; status only still runs the task.
fn reply_risk(text_replies: bool) -> &'static str {
    if text_replies {
        say(
            "Answers go to WeChat and may contain private data.",
            "回答将发到微信，可能含有隐私。",
        )
    } else {
        say("Status only still runs tasks.", "仅状态也会执行任务。")
    }
}

/// Two sentences, spaced as the language expects.
fn sentences(first: &str, second: &str) -> String {
    let gap = if english() { " " } else { "" };
    format!("{first}{gap}{second}")
}

/// A grant runs with the chat's own permissions; the reply level limits
/// what WeChat receives, never what the task may do.
fn permissions(sheet: Sheet, text_replies: bool) -> Sheet {
    sheet.callout(
        Tone::Warning,
        say("Uses this chat’s permissions", "沿用会话权限"),
        sentences(
            say(
                "It can use tools and write files.",
                "可使用工具、写入文件。",
            ),
            reply_risk(text_replies),
        ),
    )
}

fn with_terms(mut sheet: Sheet, terms: &Terms, phone_english: bool) -> Sheet {
    for (label, value, exact) in terms.facts(phone_english) {
        sheet = if exact {
            sheet.exact(label, value)
        } else {
            sheet.fact(label, value)
        };
    }
    sheet
}

/// Reviewing one chat from the Add chat picker.
pub(super) fn grant_chat(
    name: &str,
    id: &str,
    cwd: &str,
    terms: &Terms,
    phone_english: bool,
) -> Sheet {
    let sheet = permissions(
        Sheet::new(fill(say("Give WeChat “{}”?", "授权「{}」给微信？"), name))
            .subtitle(subtitle(id)),
        terms.text_replies,
    );
    with_terms(folder_fact(sheet, cwd), terms, phone_english)
        .safe(say("Back to Edit", "返回修改"))
        .primary(say("Grant Access", "授权会话"), Intent::Grant)
}

/// What the share review shows about one project.
pub(super) struct ProjectReview<'a> {
    pub name: &'a str,
    pub id: &'a str,
    pub root: &'a str,
    /// Eligible chats Codex lists now, or "?" if it could not count them.
    pub count: String,
    /// Chats in this folder with their own grant, reviewed or not.
    pub overlapping: Vec<Line>,
}

pub(super) fn share_project(p: &ProjectReview, terms: &Terms, phone_english: bool) -> Sheet {
    let sheet = Sheet::new(fill(
        say("Share “{}” with WeChat?", "共享「{}」给微信？"),
        p.name,
    ))
    .subtitle(subtitle(p.id))
    .callout(
        Tone::Warning,
        say(
            "Includes current and future chats",
            "包含现有和以后新增的会话",
        ),
        sentences(
            say(
                "Each uses its own permissions: tools and file writes.",
                "沿用会话权限，可使用工具、写入文件。",
            ),
            reply_risk(terms.text_replies),
        ),
    );
    let mut sheet = with_terms(
        folder_fact(sheet, p.root).fact(say("Chats now", "现有会话"), p.count.clone()),
        terms,
        phone_english,
    );
    if !p.overlapping.is_empty() {
        sheet = sheet
            .fact(
                say("Own grants", "单独授权"),
                fill(
                    say("{} chats keep their own settings", "{} 个会话保留各自设置"),
                    &p.overlapping.len().to_string(),
                ),
            )
            .details(
                say("Show these chats", "查看这些会话"),
                lines(&p.overlapping),
            );
    }
    sheet
        .note(say(
            "Chats started from WeChat are read-only. Renaming asks first.",
            "微信新建的会话只读，改名需确认。",
        ))
        .safe(say("Back to Edit", "返回修改"))
        .primary(say("Share Project", "共享项目"), Intent::Grant)
}

/// Confirming a grant saved before 0.9.1.
pub(super) fn review_grant(name: &str, grant: &Grant, lasts: &str) -> Sheet {
    let mut sheet = folder_fact(
        permissions(
            Sheet::new(fill(say("Use “{}” again?", "重新启用「{}」？"), name))
                .subtitle(subtitle(&grant.thread_id)),
            grant.allow_text_reply,
        ),
        &grant.cwd,
    )
    .exact(say("Command", "指令"), format!("/use {}", grant.alias));
    if let Some(label) = &grant.label {
        sheet = sheet.fact(say("Nickname", "昵称"), label.clone());
    }
    sheet
        .fact(say("Replies", "回复"), reply_mode(grant.allow_text_reply))
        .fact(say("Lasts", "期限"), lasts)
        .note(say(
            "Saved by an older version and unused until confirmed. It then belongs to the Codex account signed in now.",
            "旧版本保存，确认前不会使用。确认后归属当前登录的 Codex 账号。",
        ))
        .safe(say("Cancel", "取消"))
        .primary(say("Use Again", "重新启用"), Intent::Grant)
}

/// One folded line per remaining alias: the name to type, then how it replies.
fn lines(list: &[Line]) -> Vec<String> {
    list.iter()
        .map(|l| {
            let mut parts = vec![l.alias.clone()];
            if let Some(name) = &l.project {
                parts.push(fill(say("project “{}”", "项目「{}」"), name));
            }
            parts.push(reply_mode(l.text_replies).to_owned());
            if l.pending {
                parts.push(say("waiting for review", "待复核").to_owned());
            }
            parts.join("  ·  ")
        })
        .collect()
}

/// "2 chats · 1 project · the read-only chat", plus grants waiting for a review.
pub(super) fn remaining_summary(r: &Remaining) -> String {
    let mut out = if english() {
        format!(
            "{} {} · {} {} · the default chat",
            r.chats,
            if r.chats == 1 { "chat" } else { "chats" },
            r.projects,
            if r.projects == 1 {
                "project"
            } else {
                "projects"
            },
        )
    } else {
        format!("{} 个会话 · {} 个项目 · 默认聊天", r.chats, r.projects)
    };
    if r.pending > 0 {
        out.push_str(&fill(
            say(" ({} waiting for review)", "（另有 {} 个待复核）"),
            &r.pending.to_string(),
        ));
    }
    out
}

fn remaining_details(sheet: Sheet, r: &Remaining) -> Sheet {
    let mut all = vec![format!(
        "safe  ·  {}",
        say("read-only, no tools", "只读，不使用工具")
    )];
    all.extend(lines(&r.lines));
    sheet
        .fact(say("Still usable", "仍可使用"), remaining_summary(r))
        .details(say("Show what stays", "查看仍可使用的内容"), all)
}

fn still_running() -> &'static str {
    say(
        "Tasks already sent may still finish.",
        "已发出的任务可能仍会完成。",
    )
}

fn project_names(reach: &[Reach]) -> String {
    let names: Vec<String> = reach.iter().map(|r| r.name.clone()).collect();
    names.join(say("”, “", "」「"))
}

/// Removing one chat grant, in the case `impact` describes.
pub(super) fn revoke_chat(grant: &Grant, impact: &ChatRevoke, left: &Remaining) -> Sheet {
    let shown = grant.label.as_deref().unwrap_or(&grant.alias);
    let sheet = Sheet::new(fill(
        say("Remove the grant for “{}”?", "移除「{}」的单独授权？"),
        shown,
    ))
    .subtitle(subtitle(&grant.thread_id));
    let now = reply_mode(grant.allow_text_reply);
    let (sheet, verb, intent) = match impact {
        ChatRevoke::Unused => (
            sheet
                .callout(
                    Tone::Info,
                    say("Not in use", "此授权未在使用"),
                    say(
                        "It waits for a review, so WeChat cannot use it now.",
                        "它在等待复核，微信目前无法使用。",
                    ),
                )
                .fact(say("Replies", "回复"), now),
            say("Remove Grant", "移除授权"),
            Intent::Destructive,
        ),
        ChatRevoke::Lost => (
            sheet
                .callout(
                    Tone::Danger,
                    say("WeChat loses this chat", "微信将无法访问此会话"),
                    still_running(),
                )
                .fact(say("Replies", "回复"), now),
            say("Remove Access", "移除访问"),
            Intent::Destructive,
        ),
        ChatRevoke::FolderMatch(reach) => (
            sheet
                .callout(
                    Tone::Warning,
                    say("WeChat may still reach it", "微信可能仍可访问"),
                    fill(
                        say(
                            "If it belongs to “{}”, WeChat can still reach it through the project.",
                            "若该会话属于「{}」，微信仍可通过项目访问。",
                        ),
                        &project_names(reach),
                    ),
                )
                .fact(say("Replies now", "当前回复"), now)
                .fact(
                    say("After removal", "移除后"),
                    say("The project’s setting, if it belongs", "若属于项目，按项目设置"),
                ),
            say("Remove Grant", "移除单独授权"),
            Intent::Destructive,
        ),
        ChatRevoke::Widens(reach) => (
            sheet
                .callout(
                    Tone::Danger,
                    say("Answers may reach WeChat", "回答可能发到微信"),
                    fill(
                        say(
                            "If it belongs to “{}”, WeChat gets the status and answer instead of status only. To avoid this, stop sharing the project first.",
                            "若属于「{}」，微信将从仅收状态改为收到状态和回答。如需避免，请先停止共享该项目。",
                        ),
                        &project_names(reach),
                    ),
                )
                .fact(say("Replies now", "当前回复"), now)
                .fact(
                    say("After removal", "移除后"),
                    say("Status + answer, if it belongs", "若属于项目，状态和回答"),
                ),
            say("Remove and Allow Answers", "移除并允许回答"),
            Intent::Widen,
        ),
    };
    remaining_details(folder_fact(sheet, &grant.cwd), left)
        .safe(say("Cancel", "取消"))
        .primary(verb, intent)
}

/// Stopping a project share; individual grants in its folder stay.
pub(super) fn revoke_project(
    project: &ProjectGrant,
    impact: &ProjectRevoke,
    left: &Remaining,
) -> Sheet {
    let shown = project.label.as_deref().unwrap_or(&project.name);
    let body = if impact.kept.is_empty() {
        still_running().to_owned()
    } else {
        format!(
            "{} {}",
            fill(
                say(
                    "{} chats with their own grant are not affected.",
                    "单独授权的 {} 个会话不受影响。",
                ),
                &impact.kept.len().to_string(),
            ),
            still_running()
        )
    };
    let mut sheet = folder_fact(
        Sheet::new(fill(say("Stop sharing “{}”?", "停止共享「{}」？"), shown))
            .subtitle(subtitle(&project.project_id))
            .callout(
                Tone::Danger,
                say(
                    "WeChat can no longer reach or start chats through this project",
                    "微信不能再通过项目访问或新建会话",
                ),
                body,
            ),
        &project.root,
    );
    if impact.pending > 0 {
        sheet = sheet.fact(
            say("Waiting for review", "待复核"),
            fill(
                say(
                    "{} grants, unused until reviewed",
                    "{} 个授权，复核前不会使用",
                ),
                &impact.pending.to_string(),
            ),
        );
    }
    remaining_details(sheet, left)
        .safe(say("Cancel", "取消"))
        .primary(say("Stop Sharing", "停止共享"), Intent::Destructive)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::macos::sheet::Answer;

    fn grant(alias: &str, text: bool) -> Grant {
        Grant {
            results: false,
            alias: alias.into(),
            thread_id: "33333333-3333-4333-8333-333333abcdef".into(),
            cwd: "/w/site".into(),
            allow_text_reply: text,
            generation: 0,
            owner_tag: "o".into(),
            label: None,
            expires_ms: None,
            codex_account: Some("a".into()),
        }
    }

    fn left() -> Remaining {
        Remaining {
            chats: 1,
            projects: 0,
            pending: 2,
            lines: vec![Line {
                alias: "docs".into(),
                project: None,
                text_replies: false,
                pending: false,
            }],
        }
    }

    #[test]
    fn widening_has_its_own_intent_and_wording() {
        let reach = vec![Reach {
            alias: "site".into(),
            name: "Site".into(),
            text_replies: true,
        }];
        let widen = revoke_chat(
            &grant("a", false),
            &ChatRevoke::Widens(reach.clone()),
            &left(),
        );
        assert_eq!(widen.primary.as_ref().map(|p| p.1), Some(Intent::Widen));
        assert_eq!(widen.callout.as_ref().map(|c| c.tone), Some(Tone::Danger));
        let keep = revoke_chat(&grant("a", true), &ChatRevoke::FolderMatch(reach), &left());
        assert_eq!(
            keep.primary.as_ref().map(|p| p.1),
            Some(Intent::Destructive)
        );
        assert_eq!(keep.callout.as_ref().map(|c| c.tone), Some(Tone::Warning));
        for sheet in [widen, keep] {
            assert_eq!(sheet.keys().escape, Answer::Safe);
            assert_eq!(sheet.keys().enter, None, "Return never removes");
        }
    }

    #[test]
    fn the_review_warning_matches_the_reply_level() {
        let text = |g: &Grant| review_grant("Site", g, "Never").callout.unwrap().body;
        let answers = text(&grant("a", true));
        assert!(answers.ends_with(reply_risk(true)), "{answers}");
        assert!(!answers.contains(reply_risk(false)), "{answers}");
        let status = text(&grant("a", false));
        assert!(status.ends_with(reply_risk(false)), "{status}");
        assert_ne!(reply_risk(true), reply_risk(false));
    }

    #[test]
    fn revoke_details_list_each_remaining_alias_once() {
        let sheet = revoke_chat(&grant("a", false), &ChatRevoke::Lost, &left());
        let details = sheet.details.expect("details");
        assert_eq!(details.lines.len(), 2, "{:?}", details.lines);
        assert!(details.lines[0].starts_with("safe"));
        assert!(details.lines[1].starts_with("docs"));
        let summary = remaining_summary(&left());
        assert!(summary.contains('1') && summary.contains('2'), "{summary}");
    }

    #[test]
    fn long_paths_are_shown_whole_and_exact() {
        let mut g = grant("a", false);
        g.cwd = format!("/w/{}/end-differs", "deep/".repeat(80));
        let sheet = revoke_chat(&g, &ChatRevoke::Unused, &left());
        assert!(
            sheet.facts.iter().any(|f| f.exact && f.value == g.cwd),
            "never cut"
        );
        assert_eq!(sheet.callout.as_ref().map(|c| c.tone), Some(Tone::Info));
        assert_eq!(
            full_path("/w/a\u{202e}b"),
            "/w/ab",
            "invisible characters go"
        );
        assert_eq!(fill("a {} b {}", "x"), "a x b {}");
    }

    #[test]
    fn pending_lines_are_marked() {
        let mut line = left().lines[0].clone();
        line.pending = true;
        assert!(lines(&[line])[0].contains(say("waiting for review", "待复核")));
    }

    /// Text the owner reads (title, callout, note) names things, never
    /// command syntax; commands appear only as exact facts.
    fn readable(sheet: &Sheet) -> String {
        let mut out = format!("{}\n{}\n", sheet.title, sheet.note);
        if let Some(c) = &sheet.callout {
            out.push_str(&format!("{}\n{}", c.headline, c.body));
        }
        out
    }

    fn labels_once(sheet: &Sheet) {
        let mut labels: Vec<&str> = sheet.facts.iter().map(|f| f.label.as_str()).collect();
        let all = labels.clone();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), all.len(), "each fact once: {all:?}");
    }

    #[test]
    fn copy_is_short_names_things_and_states_each_fact_once() {
        let reach = vec![Reach {
            alias: "site".into(),
            name: "Site".into(),
            text_replies: true,
        }];
        let terms = Terms {
            alias: "a".into(),
            text_replies: false,
            expiry: crate::desktop::Expiry::Never,
            options: Default::default(),
        };
        let project = ProjectReview {
            name: "Site",
            id: "p-123456",
            root: "/w/site",
            count: "2".into(),
            overlapping: left().lines,
        };
        let project_grant = ProjectGrant {
            results: false,
            alias: "site".into(),
            project_id: "p-123456".into(),
            name: "Site".into(),
            root: "/w/site".into(),
            allow_text_reply: true,
            generation: 0,
            owner_tag: "o".into(),
            label: None,
            expires_ms: None,
            codex_account: "a".into(),
        };
        let kept = ProjectRevoke {
            kept: left().lines,
            pending: 1,
        };
        let sheets = [
            grant_chat("Chat", "33333333-abcdef", "/w/site", &terms, false),
            share_project(&project, &terms, false),
            review_grant("Chat", &grant("a", false), "Never"),
            revoke_chat(&grant("a", false), &ChatRevoke::Unused, &left()),
            revoke_chat(&grant("a", false), &ChatRevoke::Lost, &left()),
            revoke_chat(
                &grant("a", true),
                &ChatRevoke::FolderMatch(reach.clone()),
                &left(),
            ),
            revoke_chat(&grant("a", false), &ChatRevoke::Widens(reach), &left()),
            revoke_project(&project_grant, &kept, &left()),
        ];
        for sheet in &sheets {
            let text = readable(sheet);
            assert!(!text.contains("/use"), "{text}");
            labels_once(sheet);
            let callout = sheet.callout.as_ref().expect("one callout states the risk");
            assert!(
                callout.headline.chars().count() <= 70,
                "{}",
                callout.headline
            );
            assert!(callout.body.chars().count() <= 130, "{}", callout.body);
        }
        // The widening case says to stop sharing first, and names the project.
        let widen = readable(&sheets[6]);
        assert!(widen.contains("Site"), "{widen}");
        assert!(
            widen.contains(say("stop sharing the project first", "请先停止共享该项目")),
            "{widen}"
        );
        // Stopping a share says individual grants are not affected.
        assert!(
            readable(&sheets[7]).contains(say("not affected", "不受影响")),
            "individual grants stay"
        );
    }
}
