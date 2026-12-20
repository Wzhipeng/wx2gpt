//! Guide: what to type in WeChat first, then a short check of this Mac.

use objc2::sel;
use objc2_app_kit::{NSColor, NSView};

use super::super::controls::{caption, rect, rule, text, tile};
use super::super::layout::Layout;
use crate::desktop::macos::app::readiness::Status;
use crate::desktop::macos::{localization, tr, Controller};
use crate::desktop::Profile;

const ROW: f64 = 50.;

impl Controller {
    pub(in crate::desktop::macos) fn guide_page(&self, view: &NSView, l: &Layout, meta: &Profile) {
        self.header(
            view,
            l,
            tr("Guide"),
            tr("Send these to ClawBot in WeChat. Click a command to copy it."),
            &[],
        );
        let menu = if localization::english() {
            "/menu"
        } else {
            "菜单"
        };
        // (command or None for a plain step, meaning)
        let steps: [(Option<&str>, &str); 5] = [
            (
                Some(menu),
                "Open the numbered menu: projects, conversations and New.",
            ),
            (
                None,
                "Reply with a number to choose. Plain text then goes to that chat.",
            ),
            (
                Some("/ask safe Reply OK"),
                "Ask the read-only chat once without switching.",
            ),
            (
                Some("/status"),
                "See where messages go and whether a reply is pending.",
            ),
            (
                Some("/leave"),
                "Leave the chosen chat and return to read-only chat.",
            ),
        ];
        let check = self.core().check.status;
        let mac_h = 74.;
        let doc_h = ROW * steps.len() as f64 + 30. + mac_h;
        let (doc, width) = self.scroll_list(view, l.body, doc_h);
        let top = doc.frame().size.height;
        let command_w = (width * 0.3).clamp(150., 220.);
        let text_x = 18. + command_w + 14.;
        for (i, (command, meaning)) in steps.iter().enumerate() {
            let y = top - 4. - ROW * (i + 1) as f64;
            if i > 0 {
                rule(&doc, rect(18., y + ROW, width - 32., 1.));
            }
            match command {
                Some(command) => {
                    self.command(&doc, command, rect(14., y + 10., command_w, 30.));
                }
                None => {
                    text(
                        &doc,
                        tr("1, 2, 3…"),
                        rect(22., y + 15., command_w - 8., 20.),
                        13.,
                        0.2,
                    );
                }
            }
            text(
                &doc,
                tr(meaning),
                rect(text_x, y + 15., width - text_x - 14., 20.),
                13.,
                0.,
            );
        }
        // This Mac: Codex status and the next step, below the phone steps.
        let y = top - 4. - ROW * steps.len() as f64 - 30.;
        caption(&doc, tr("On this Mac"), rect(18., y + 6., width - 36., 18.));
        let y = y - mac_h;
        let ready = check == Status::Ready;
        tile(
            &doc,
            if ready {
                "checkmark.circle.fill"
            } else {
                "exclamationmark.triangle.fill"
            },
            18.,
            y + 26.,
            &*if ready {
                NSColor::systemGreenColor()
            } else {
                NSColor::systemOrangeColor()
            },
        );
        let button_w = 130.;
        let text_w = width - 66. - button_w - 30.;
        text(
            &doc,
            tr(check.label()),
            rect(66., y + 44., text_w, 20.),
            13.5,
            0.26,
        );
        let next = if meta.binding.is_none() {
            tr("Next: pair WeChat on the Conversations page.")
        } else {
            tr(check.guidance())
        };
        caption(&doc, next, rect(66., y + 22., text_w, 18.));
        self.button(
            &doc,
            "Check again",
            sel!(checkCodex:),
            rect(width - button_w - 14., y + 30., button_w, 30.),
            check != Status::Checking,
        );
    }
}
