//! Per grant opt-in: a task's file changes (变更 / diff) and the files it
//! delivers (验收 / deliver) may come back to WeChat. Off for every grant
//! until turned on here; impossible for status-only grants. Saving it
//! changes access, so a running connection restarts with the new terms.

use objc2::DefinedClass;

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Intent, Sheet, Tone};
use crate::desktop::macos::window::{key_at, still_current, GrantKind};
use crate::desktop::macos::Controller;

/// What the opt-in covers, shared by the sheets and the docs wording.
fn what_comes_back() -> &'static str {
    say(
        "diff: the code changes Codex reported for a WeChat task. deliver + request: images and files that task exported (PNG, JPEG, text, Markdown, PDF).",
        "变更：查看 Codex 报告的代码改动。验收 + 要求：回传本次任务导出的图片和文件（PNG、JPEG、文本、Markdown、PDF）。",
    )
}

/// The review for turning it on or off for one grant named `name`.
fn results_sheet(name: &str, project: bool, on: bool) -> Sheet {
    let scope = if project {
        say("This project, incl. future chats", "该项目，含以后的会话")
    } else {
        say("This chat only", "仅此会话")
    };
    if !on {
        return Sheet::new(
            say(
                "Stop returning changes and files for “{}”?",
                "停止回传「{}」的改动和文件？",
            )
            .replacen("{}", name, 1),
        )
        .fact(say("Scope", "范围"), scope)
        .note(say(
            "Text replies stay as they are. Nothing already sent can be recalled.",
            "文字回复不变。已发出的内容无法撤回。",
        ))
        .safe(say("Cancel", "取消"))
        .primary(say("Turn Off", "关闭"), Intent::Destructive);
    }
    Sheet::new(
        say(
            "Return changes and files for “{}”?",
            "回传「{}」的改动和文件？",
        )
        .replacen("{}", name, 1),
    )
    .callout(
        Tone::Warning,
        say(
            "Code and files may be private",
            "代码和文件可能包含隐私",
        ),
        say(
            "Only text is checked for likely secrets. Images and PDFs can expose private data. Only use with trusted projects.",
            "仅检查文字中的常见密钥，图片和 PDF 可能包含隐私。只为可信项目开启。",
        ),
    )
    .fact(say("Scope", "范围"), scope)
    .fact(say("Comes back", "回传内容"), what_comes_back())
    .fact(
        say("Not included", "不包括"),
        say(
            "Edits Codex did not report (shell or binary). wx2gpt itself takes no screenshots; the task may still use its own tools.",
            "Codex 未报告的改动（命令行或二进制）。wx2gpt 本身不截屏，但任务可能使用自己的工具。",
        ),
    )
    .note(say(
        "Turn off here any time. Revoking the chat stops it too.",
        "可随时在这里关闭。撤销会话也会停止回传。",
    ))
    .safe(say("Cancel", "取消"))
    .primary(say("Turn On", "开启"), Intent::Widen)
}

/// Shown instead for a status-only grant: answers cannot come back, so
/// neither can changes or files.
fn status_only_sheet(name: &str) -> Sheet {
    Sheet::new(say("“{}” returns status only", "「{}」仅返回状态").replacen("{}", name, 1))
        .note(say(
            "Changes and files need text replies. Share it again with Filtered text to use them.",
            "回传改动和文件需要文字回复。请以「过滤后的文字」重新共享后再开启。",
        ))
        .safe(say("OK", "好"))
}

impl Controller {
    /// The reply chip of a row: review turning results on or off.
    pub(in crate::desktop::macos) fn edit_results(&self, tag: isize) {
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
        let found = if project {
            before
                .active_project_grants()
                .into_iter()
                .find(|g| g.alias == key.alias)
                .map(|g| {
                    (
                        g.project_id.clone(),
                        g.label.clone().unwrap_or_else(|| g.name.clone()),
                        g.allow_text_reply,
                        g.results,
                    )
                })
        } else {
            before
                .active_grants()
                .into_iter()
                .find(|g| g.alias == key.alias && !g.needs_review())
                .map(|g| {
                    (
                        g.thread_id.clone(),
                        g.label.clone().unwrap_or_else(|| g.alias.clone()),
                        g.allow_text_reply,
                        g.results,
                    )
                })
        };
        let Some((id, name, text, results)) = found else {
            return;
        };
        if !text {
            self.show(status_only_sheet(&name));
            return;
        }
        let on = !results;
        let alias = key.alias;
        self.change_access(&before, results_sheet(&name, project, on), |store| {
            if project {
                store.set_project_results(&alias, &id, on)
            } else {
                store.set_grant_results(&alias, &id, on)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_on_widens_and_states_the_risk_and_scope() {
        let intent = |s: &Sheet| s.primary.as_ref().map(|p| p.1);
        let on = results_sheet("web", false, true);
        assert_eq!(intent(&on), Some(Intent::Widen));
        assert!(on.callout.is_some());
        let off = results_sheet("web", true, false);
        assert_eq!(intent(&off), Some(Intent::Destructive));
        assert!(off.callout.is_none());
        assert_eq!(intent(&status_only_sheet("web")), None);
    }
}
