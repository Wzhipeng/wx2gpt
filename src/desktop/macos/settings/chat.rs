//! The default chat's level: one four-option choice used in Settings, when
//! pairing or importing, and once after updating from a version without
//! it. Each use shows what every level allows before anything is saved;
//! Return never saves (the action may widen access) and Esc is safe.

use objc2::DefinedClass;

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Answer, Field, Intent, Sheet, Tone};
use crate::desktop::macos::Controller;
use crate::desktop::ChatMode;
use crate::platform;

/// Short name of a level.
pub(in crate::desktop::macos) fn mode_title(m: ChatMode) -> &'static str {
    match m {
        ChatMode::Mac => say("This Mac", "整台 Mac"),
        ChatMode::FollowCodex => say("Follow Codex", "跟随 Codex"),
        ChatMode::Workspace => say("Workspace", "工作区写入"),
        ChatMode::ReadOnly => say("Read only", "只读"),
    }
}

/// What a level allows, in one line.
pub(in crate::desktop::macos) fn mode_scope(m: ChatMode) -> &'static str {
    match m {
        ChatMode::Mac => say(
            "Runs commands, reads and changes any file this Mac user can, within macOS permissions.",
            "可运行命令，读写本机用户能访问的任何文件，受 macOS 权限限制。",
        ),
        ChatMode::FollowCodex => say(
            "Uses this Mac’s Codex settings, which may be full access. WeChat cannot approve steps.",
            "使用本机 Codex 设置，可能是完全访问。微信无法批准操作。",
        ),
        ChatMode::Workspace => say(
            "Writes in its workspace and temporary folders, and can read files elsewhere. No network.",
            "可写入工作区和临时目录，也可读取其他位置的文件。无网络。",
        ),
        ChatMode::ReadOnly => say("Text replies only, no tools.", "只回复文字，不使用工具。"),
    }
}

/// "整台 Mac · 可运行命令和读写文件": the caption under 默认聊天.
pub(in crate::desktop::macos) fn mode_caption(m: ChatMode) -> String {
    let short = match m {
        ChatMode::Mac => say("commands and files", "可运行命令和读写文件"),
        ChatMode::FollowCodex => say("your Codex settings", "按本机 Codex 设置"),
        ChatMode::Workspace => say("workspace and temporary folders", "写入工作区和临时目录"),
        ChatMode::ReadOnly => say("no tools", "不使用工具"),
    };
    format!("{} · {short}", mode_title(m))
}

/// Adds the choice (as the next field) and what each level allows.
pub(in crate::desktop::macos) fn with_chat_choice(mut sheet: Sheet, chosen: ChatMode) -> Sheet {
    let titles = ChatMode::ALL
        .iter()
        .map(|m| mode_title(*m).to_owned())
        .collect();
    sheet = sheet.field(Field::choice(
        say("Default chat", "默认聊天"),
        titles,
        chosen.index(),
        ChatMode::NEW_PAIRING.index(),
    ));
    for m in ChatMode::ALL {
        sheet = sheet.fact(mode_title(m), mode_scope(m));
    }
    sheet
}

/// The level picked in field `i` of a form.
pub(in crate::desktop::macos) fn chosen(values: &[String], i: usize) -> ChatMode {
    ChatMode::at(
        values
            .get(i)
            .and_then(|v| v.parse().ok())
            .unwrap_or(usize::MAX),
    )
}

/// Who the level applies to; what each level allows is in the facts.
fn who_callout(sheet: Sheet) -> Sheet {
    sheet.callout(
        Tone::Warning,
        say(
            "Your WeChat can direct Codex on this Mac",
            "你的微信可指挥本机 Codex",
        ),
        say(
            "Only this Mac can change the level, not WeChat.",
            "权限只能在这台 Mac 上更改，微信无法更改。",
        ),
    )
}

/// One use of the choice: its sheet, what is picked first, and its buttons.
struct Question {
    sheet: Sheet,
    picked: ChatMode,
    cancel: &'static str,
    primary: &'static str,
    /// Saved on Cancel, Esc or close (the upgrade question); `None` changes
    /// nothing.
    dismissed: Option<ChatMode>,
}

impl Controller {
    /// Settings → Default chat → Change…
    pub(in crate::desktop::macos) fn edit_chat_mode(&self) {
        let before = self.meta();
        let Some(binding) = &before.binding else {
            return;
        };
        self.choose_chat_mode(Question {
            sheet: Sheet::new(say("Default chat permission", "默认聊天权限")),
            picked: binding.chat_mode(),
            cancel: say("Cancel", "取消"),
            primary: say("Save", "保存"),
            dismissed: None,
        });
    }

    /// Once after updating: a binding saved before 0.9.3 has no level and
    /// acts as read only. This Mac is picked first but only Enable saves
    /// it; Keep Read Only and Esc save read only, which is not asked again.
    /// Return does nothing.
    pub(in crate::desktop::macos) fn offer_chat_choice(&self) {
        let meta = self.meta();
        if !meta.binding.as_ref().is_some_and(|b| b.needs_chat_choice())
            || self.ivars().in_modal.get()
        {
            return;
        }
        self.choose_chat_mode(Question {
            sheet: Sheet::new(say(
                "Choose the default chat permission",
                "选择默认聊天权限",
            ))
            .subtitle(say(
                "New in this version. Until you enable a level, it stays read only.",
                "本版本新增。启用前保持只读。",
            )),
            picked: ChatMode::NEW_PAIRING,
            cancel: say("Keep Read Only", "保持只读"),
            primary: say("Enable", "启用"),
            dismissed: Some(ChatMode::ReadOnly),
        });
    }

    /// One sheet, one save.
    fn choose_chat_mode(&self, q: Question) {
        let before = self.meta();
        let sheet = with_chat_choice(who_callout(q.sheet), q.picked);
        let sheet = if self.worker_running() {
            sheet.note(crate::desktop::macos::sheet::reconnect_note())
        } else {
            sheet
        };
        let sheet = sheet.safe(q.cancel).primary(q.primary, Intent::Grant);
        let (answer, picked) = self.form(sheet, |v| Ok(chosen(v, 0)));
        let mode = match (answer, picked, q.dismissed) {
            (Answer::Primary, Some(m), _) => m,
            (_, _, Some(m)) => m,
            _ => return,
        };
        let unchanged = before
            .binding
            .as_ref()
            .is_some_and(|b| b.chat == Some(mode) && !b.needs_chat_choice());
        if unchanged {
            return;
        }
        self.apply_access(&before, |store| {
            store.set_chat_mode(mode, platform::now_ms())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_level_has_a_name_scope_and_caption() {
        for m in ChatMode::ALL {
            assert!(!mode_title(m).is_empty());
            assert!(!mode_scope(m).is_empty());
            assert!(mode_caption(m).starts_with(mode_title(m)));
        }
        assert_eq!(chosen(&["0".into()], 0), ChatMode::Mac);
        assert_eq!(chosen(&["3".into()], 0), ChatMode::ReadOnly);
        assert_eq!(chosen(&["x".into()], 0), ChatMode::ReadOnly, "fails closed");
        assert_eq!(chosen(&[], 0), ChatMode::ReadOnly);
    }

    #[test]
    fn the_choice_never_saves_on_return() {
        let sheet = with_chat_choice(Sheet::new("t"), ChatMode::Mac)
            .safe("Cancel")
            .primary("Save", Intent::Grant);
        assert_eq!(sheet.keys().enter, None);
        assert_eq!(sheet.keys().escape, Answer::Safe);
        assert_eq!(sheet.facts.len(), 4, "every level explained once");
    }
}
