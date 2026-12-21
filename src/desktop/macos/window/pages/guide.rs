//! Guide: what to send in WeChat, in the phone's language, then a short
//! check of this Mac.

use objc2::sel;
use objc2_app_kit::{NSColor, NSView};

use super::super::controls::{caption, rect, rule, text, tile};
use super::super::layout::Layout;
use crate::desktop::macos::access::grant_options::phone_command;
use crate::desktop::macos::app::readiness::Status;
use crate::desktop::macos::{tr, Controller};
use crate::desktop::{Profile, SAFE_ALIAS};

const ROW: f64 = 50.;

struct Section {
    title: &'static str,
    /// What to send, in the phone's language, and what it does.
    steps: Vec<(String, &'static str)>,
}

/// Examples first, then the ways out, how long things last, and the typed
/// shortcuts. Every example is a whole message that works as sent: it names
/// a conversation that is actually shared (the shortest name, so it fits),
/// or the safe chat.
fn sections(meta: &Profile) -> [Section; 4] {
    let say = |zh: &str, en: &str| if meta.phone_english { en } else { zh }.to_owned();
    let shared = meta
        .active_grants()
        .into_iter()
        .map(|g| (g.alias.as_str(), g.label.as_deref()))
        .chain(
            meta.active_project_grants()
                .into_iter()
                .map(|p| (p.alias.as_str(), p.label.as_deref())),
        )
        .map(|(alias, label)| (alias, label.unwrap_or(alias)))
        .min_by_key(|(_, name)| name.chars().count());
    let switch_to = match shared {
        Some((_, name)) => phone_command(meta.phone_english, name),
        None => say("切换", "switch"),
    };
    let alias = shared.map_or(SAFE_ALIAS, |(alias, _)| alias);
    [
        Section {
            title: "Everyday",
            steps: vec![
                (say("切换", "switch"), "Pick a chat by number."),
                (switch_to, "Switch while a task runs."),
                (say("只问", "ask once"), "Ask another chat once."),
            ],
        },
        Section {
            title: "Ways out",
            steps: vec![
                (say("取消", "cancel"), "Close a menu. Tasks keep running."),
                (say("退出", "exit"), "Back to the read-only chat."),
                (say("任务", "tasks"), "Stop read-only tasks only."),
                (say("暂停", "pause"), "Pause all. Resume on this Mac."),
            ],
        },
        Section {
            title: "How long things are kept",
            steps: vec![
                (say("收藏", "favorite"), "Save the current chat."),
                (say("常用", "favorites"), "Favorites, kept until restart."),
                (say("今日", "today"), "Tasks reset on restart too."),
                (
                    say("今日消息", "dot inbox"),
                    "Dot excerpts, cleared at midnight.",
                ),
            ],
        },
        Section {
            title: "Advanced",
            steps: vec![
                (format!("/use {alias}"), "Switch by alias."),
                (
                    format!("/ask {SAFE_ALIAS} {}", say("回复 OK", "Reply OK")),
                    "Ask the read-only chat once.",
                ),
            ],
        },
    ]
}

const HEADING: f64 = 30.;

impl Controller {
    pub(in crate::desktop::macos) fn guide_page(&self, view: &NSView, l: &Layout, meta: &Profile) {
        self.header(
            view,
            l,
            tr("Guide"),
            tr("Send these in WeChat; click one to copy. They follow the phone language set in Settings, not this window's."),
            &[],
        );
        let sections = sections(meta);
        let check = self.core().check.status;
        let mac_h = 74.;
        let rows: usize = sections.iter().map(|s| s.steps.len()).sum();
        let doc_h = ROW * rows as f64 + HEADING * (sections.len() + 1) as f64 + mac_h;
        let (doc, width) = self.scroll_list(view, l.body, doc_h);
        let command_w = (width * 0.3).clamp(150., 220.);
        let text_x = 18. + command_w + 14.;
        let mut y = doc.frame().size.height - 4.;
        for section in &sections {
            y -= HEADING;
            caption(&doc, tr(section.title), rect(18., y + 6., width - 36., 18.));
            for (i, (send, meaning)) in section.steps.iter().enumerate() {
                y -= ROW;
                if i > 0 {
                    rule(&doc, rect(18., y + ROW, width - 32., 1.));
                }
                self.command(&doc, send, rect(14., y + 10., command_w, 30.));
                text(
                    &doc,
                    tr(meaning),
                    rect(text_x, y + 15., width - text_x - 14., 20.),
                    13.,
                    0.,
                );
            }
        }
        // This Mac: Codex status and the next step, below the phone steps.
        y -= HEADING;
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
