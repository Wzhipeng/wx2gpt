//! App sheets: every confirmation, form and notice the app shows itself,
//! in one modern panel instead of system alerts. A sheet has a title and
//! subtitle, a key callout, labeled facts, optional details and fields, a
//! note and trailing actions. Esc always takes the safe way out; Return
//! never grants, widens or removes anything.
//!
//! The only system alert left is the startup failure before any window.

mod model;
mod panel;
mod view;

pub(super) use model::{Answer, Field, FieldKind, Intent, Invalid, Sheet, Tone};
pub(super) use panel::run_modal;

use objc2::DefinedClass;
use objc2::MainThreadOnly;

use super::localization::say;
use super::Controller;
use view::SheetView;

/// Added to a sheet when confirming restarts the running connection.
pub(super) fn reconnect_note() -> &'static str {
    say(
        "WeChat reconnects. The current selection clears; replies being sent may stop.",
        "将重新连接微信，当前选择会清除，发送中的回复可能中断。",
    )
}

/// The one message for text over its limit, shown while typing and on Save.
pub(super) fn too_long(max: usize) -> String {
    say("Up to {} characters.", "最多 {} 个字符。").replacen("{}", &max.to_string(), 1)
}

impl Field {
    pub fn guided(
        mut self,
        page: super::setup_page::SetupPage,
        link: &'static str,
        hint: &'static str,
    ) -> Self {
        self.guide = Some(model::FieldGuide { page, link, hint });
        self
    }

    pub fn text(label: &str, value: &str, max: usize, placeholder: &str) -> Field {
        Field {
            guide: None,
            label: label.to_owned(),
            kind: FieldKind::Text(max),
            value: value.to_owned(),
            default: value.to_owned(),
            placeholder: placeholder.to_owned(),
        }
    }

    pub fn secure(label: &str) -> Field {
        Field {
            guide: None,
            label: label.to_owned(),
            kind: FieldKind::Secure,
            value: String::new(),
            default: String::new(),
            placeholder: String::new(),
        }
    }

    pub fn number(label: &str, value: u32, default: u32, unit: &str) -> Field {
        Field {
            guide: None,
            label: label.to_owned(),
            kind: FieldKind::Number(unit.to_owned()),
            value: value.to_string(),
            default: default.to_string(),
            placeholder: String::new(),
        }
    }

    pub fn choice(label: &str, titles: Vec<String>, chosen: usize, default: usize) -> Field {
        Field {
            guide: None,
            label: label.to_owned(),
            kind: FieldKind::Choice(titles),
            value: chosen.to_string(),
            default: default.to_string(),
            placeholder: String::new(),
        }
    }
}

impl Controller {
    /// Shows a sheet until one of its actions is chosen.
    pub(super) fn show(&self, sheet: Sheet) -> Answer {
        self.form(sheet, |_| Ok(())).0
    }

    /// Shows a sheet whose primary action must pass `check`. A refusal is
    /// shown under the field it names and the sheet stays open with what
    /// was typed. Values are text as typed, or a choice's index.
    pub(super) fn form<T>(
        &self,
        sheet: Sheet,
        mut check: impl FnMut(&[String]) -> Result<T, Invalid>,
    ) -> (Answer, Option<T>) {
        let view = SheetView::build(self.mtm(), &sheet);
        // Sheets can open over the picker; restore its modal state after.
        let outer = self.ivars().in_modal.replace(true);
        let result = loop {
            match view.run() {
                Answer::Primary => match check(&view.values()) {
                    Ok(value) => break (Answer::Primary, Some(value)),
                    Err(why) => view.show_invalid(Some(&why)),
                },
                other => break (other, None),
            }
        };
        view.close();
        self.ivars().in_modal.set(outer);
        result
    }

    /// A notice with one OK button: a failure or a result to read.
    pub(super) fn inform(&self, tone: Tone, title: &str, headline: &str, body: &str) {
        self.show(
            Sheet::new(title)
                .callout(tone, headline, body)
                .primary(say("OK", "好"), Intent::Confirm),
        );
    }
}
