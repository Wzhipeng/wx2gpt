//! What WeChat gets back from one shared chat or project, changed in place
//! from its row: status only, status and answer, or also changes and files.
//! Choosing asks first and says what changes. Saving changes access, so a
//! running connection restarts with the new terms and stale edits are
//! refused. A chat waiting for a review keeps its terms until reviewed.

use objc2::DefinedClass;

use crate::desktop::macos::access::grant_options::id_tail;
use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Answer, Field, Intent, Invalid, Sheet, Tone};
use crate::desktop::macos::window::{key_at, still_current, GrantKind};
use crate::desktop::macos::Controller;
use crate::desktop::{Grant, ProjectGrant, ReplyLevel};

/// The short name of a level, as on the row's chip.
pub(in crate::desktop::macos) fn level_name(level: ReplyLevel) -> &'static str {
    match level {
        ReplyLevel::Status => say("Status only", "仅状态"),
        ReplyLevel::Answer => say("Status + answer", "状态和回答"),
        ReplyLevel::AnswerAndFiles => say("Answer + files", "回答和文件"),
    }
}

/// One line on what a level means.
pub(in crate::desktop::macos) fn level_note(level: ReplyLevel) -> &'static str {
    match level {
        ReplyLevel::Status => say(
            "Tasks still run. WeChat sees their status, not the answer.",
            "任务照常执行，微信只看到状态，看不到回答。",
        ),
        ReplyLevel::Answer => say(
            "WeChat gets the status and the answer, filtered for likely secrets.",
            "微信收到状态和回答，回答会先过滤常见密钥。",
        ),
        ReplyLevel::AnswerAndFiles => say(
            "Also the code changes and files a WeChat task returns.",
            "另外回传微信任务的代码改动和文件。",
        ),
    }
}

/// What the files level covers, shared by the sheets and the docs wording.
fn what_comes_back() -> &'static str {
    say(
        "diff: the code changes Codex reported for a WeChat task. deliver + request: images and files that task exported (PNG, JPEG, text, Markdown, PDF).",
        "变更：查看 Codex 报告的代码改动。验收 + 要求：回传本次任务导出的图片和文件（PNG、JPEG、文本、Markdown、PDF）。",
    )
}

fn scope(project: bool) -> &'static str {
    if project {
        say(
            "This project, incl. future chats. Chats with their own narrower setting keep it.",
            "该项目，含以后的会话。单独设置得更窄的会话保持不变。",
        )
    } else {
        say("This chat only", "仅此会话")
    }
}

/// The choice of level for `name`, starting at the current one. The
/// subtitle names the scope and the ID's end, so a chat without a nickname
/// is still told apart.
fn choose_sheet(name: &str, project: bool, id: &str, now: ReplyLevel) -> Sheet {
    let titles = ReplyLevel::ALL
        .iter()
        .map(|l| level_name(*l).to_owned())
        .collect();
    let at = ReplyLevel::ALL.iter().position(|l| *l == now).unwrap_or(0);
    let mut sheet =
        Sheet::new(say("WeChat replies for “{}”", "「{}」的微信回复").replacen("{}", name, 1))
            .subtitle(format!("{} · ID {}", scope(project), id_tail(id)))
            .field(Field::choice(
                say("WeChat replies", "微信回复"),
                titles,
                at,
                at,
            ));
    for level in ReplyLevel::ALL {
        sheet = sheet.fact(level_name(level), level_note(level));
    }
    sheet
        .safe(say("Cancel", "取消"))
        .primary(say("Continue…", "继续…"), Intent::Confirm)
}

/// The review of one change from `from` to `to`, which differ.
fn change_sheet(name: &str, project: bool, from: ReplyLevel, to: ReplyLevel) -> Sheet {
    let title = match to {
        ReplyLevel::Status => say("Send only status for “{}”?", "「{}」只发送状态？"),
        ReplyLevel::Answer if from == ReplyLevel::Status => say(
            "Send answers for “{}” to WeChat?",
            "把「{}」的回答发到微信？",
        ),
        ReplyLevel::Answer => say(
            "Stop returning changes and files for “{}”?",
            "停止回传「{}」的改动和文件？",
        ),
        ReplyLevel::AnswerAndFiles => say(
            "Return changes and files for “{}”?",
            "回传「{}」的改动和文件？",
        ),
    };
    let mut sheet = Sheet::new(title.replacen("{}", name, 1));
    if to > from {
        sheet = if to == ReplyLevel::AnswerAndFiles {
            sheet.callout(
                Tone::Warning,
                say("Code and files may be private", "代码和文件可能包含隐私"),
                say(
                    "Only text is checked for likely secrets. Images and PDFs can expose private data. Only use with trusted projects.",
                    "仅检查文字中的常见密钥，图片和 PDF 可能包含隐私。只为可信项目开启。",
                ),
            )
        } else {
            sheet.callout(
                Tone::Warning,
                say("Answers may hold private details", "回答可能包含隐私"),
                say(
                    "They are filtered for likely secrets first; filtering is best effort.",
                    "发送前会过滤常见密钥，但无法保证全部识别。",
                ),
            )
        };
    }
    sheet = sheet
        .fact(say("Scope", "范围"), scope(project))
        .fact(say("Now", "现在"), level_name(from))
        .fact(say("After", "之后"), level_name(to));
    if to == ReplyLevel::AnswerAndFiles {
        sheet = sheet.fact(say("Comes back", "回传内容"), what_comes_back());
    }
    let note = match to {
        ReplyLevel::Status => say(
            "Tasks still run; answers stay in Codex on this Mac. Changes and files stop too. Nothing already sent can be recalled.",
            "任务照常执行，回答留在本机 Codex 中，改动和文件也停止回传。已发出的内容无法撤回。",
        ),
        ReplyLevel::Answer if from == ReplyLevel::Status => say(
            "Changes and files stay off. Uses the chat’s permissions as before.",
            "改动和文件仍保持关闭。沿用会话原有权限。",
        ),
        ReplyLevel::Answer => say(
            "Answers keep coming. Nothing already sent can be recalled.",
            "回答照常发送。已发出的内容无法撤回。",
        ),
        ReplyLevel::AnswerAndFiles => say(
            "Change it here any time.",
            "可随时在这里更改。",
        ),
    };
    let (verb, intent) = if to > from {
        (say("Allow", "允许"), Intent::Widen)
    } else {
        (say("Change", "更改"), Intent::Confirm)
    };
    sheet
        .note(note)
        .safe(say("Cancel", "取消"))
        .primary(verb, intent)
}

/// Shown instead for a chat saved by an older version.
fn review_first_sheet(name: &str) -> Sheet {
    Sheet::new(say("Review “{}” first", "请先复核「{}」").replacen("{}", name, 1))
        .note(say(
            "It was saved by an older version and isn’t used yet. Choose Review on its row, then change its replies.",
            "它由旧版本保存，目前未使用。请先点该行的「复核」，再更改回复方式。",
        ))
        .safe(say("OK", "好"))
}

impl Controller {
    /// The reply chip of a row: choose a level, review the change, save it.
    pub(in crate::desktop::macos) fn edit_replies(&self, tag: isize) {
        let key = key_at(&self.ivars().ui.borrow().grants, tag).cloned();
        let Some(key) = key else {
            return;
        };
        let before = self.meta();
        if !still_current(&before, &key) {
            self.refresh_menu(true);
            return;
        }
        let project = key.kind == GrantKind::Project;
        // The exact record shown; saving refuses if it changed meanwhile.
        let reviewed = if project {
            before
                .active_project_grants()
                .into_iter()
                .find(|g| g.alias == key.alias && g.project_id == key.id)
                .cloned()
                .map(Reviewed::Project)
        } else {
            before
                .active_grants()
                .into_iter()
                .find(|g| g.alias == key.alias && g.thread_id == key.id)
                .cloned()
                .map(Reviewed::Chat)
        };
        let Some(reviewed) = reviewed else {
            return;
        };
        let (name, now) = (reviewed.name(), reviewed.level());
        if let Reviewed::Chat(g) = &reviewed {
            if g.needs_review() {
                self.show(review_first_sheet(&name));
                return;
            }
        }
        let (answer, chosen) = self.form(choose_sheet(&name, project, &key.id, now), |v| {
            v.first()
                .and_then(|i| i.parse::<usize>().ok())
                .and_then(|i| ReplyLevel::ALL.get(i).copied())
                .ok_or_else(|| {
                    Invalid::at(0, say("Choose how WeChat replies.", "请选择微信回复方式。"))
                })
        });
        let (Answer::Primary, Some(to)) = (answer, chosen) else {
            return;
        };
        if to == now {
            return;
        }
        self.change_access(
            &before,
            change_sheet(&name, project, now, to),
            |store| match &reviewed {
                Reviewed::Project(g) => store.set_project_replies(g, to),
                Reviewed::Chat(g) => store.set_grant_replies(g, to),
            },
        );
    }
}

/// The grant a row stood for when it was clicked, as saved then.
enum Reviewed {
    Chat(Grant),
    Project(ProjectGrant),
}

impl Reviewed {
    fn name(&self) -> String {
        match self {
            Reviewed::Chat(g) => g.label.clone().unwrap_or_else(|| g.alias.clone()),
            Reviewed::Project(g) => g.label.clone().unwrap_or_else(|| g.name.clone()),
        }
    }

    fn level(&self) -> ReplyLevel {
        match self {
            Reviewed::Chat(g) => ReplyLevel::of(g.allow_text_reply, g.results),
            Reviewed::Project(g) => ReplyLevel::of(g.allow_text_reply, g.results),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn intent(s: &Sheet) -> Option<Intent> {
        s.primary.as_ref().map(|p| p.1)
    }

    #[test]
    fn widening_warns_and_narrowing_only_confirms() {
        use ReplyLevel::*;
        for (from, to) in [
            (Status, Answer),
            (Status, AnswerAndFiles),
            (Answer, AnswerAndFiles),
        ] {
            let s = change_sheet("web", false, from, to);
            assert_eq!(intent(&s), Some(Intent::Widen), "{from:?} → {to:?}");
            assert!(s.callout.is_some());
        }
        for (from, to) in [
            (Answer, Status),
            (AnswerAndFiles, Status),
            (AnswerAndFiles, Answer),
        ] {
            let s = change_sheet("web", true, from, to);
            assert_eq!(intent(&s), Some(Intent::Confirm), "{from:?} → {to:?}");
            assert!(s.callout.is_none());
        }
        assert_eq!(intent(&review_first_sheet("web")), None);
    }

    #[test]
    fn every_level_has_a_name_and_a_note() {
        for level in ReplyLevel::ALL {
            assert!(!level_name(level).is_empty() && !level_note(level).is_empty());
        }
    }
}
