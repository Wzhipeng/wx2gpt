//! Guide: what to send in WeChat, in the phone's language, then a short
//! check of this Mac.

use objc2::sel;
use objc2_app_kit::NSView;

use super::super::controls::{card, rect, rule, tile};
use super::super::layout::Layout;
use super::super::style::{self, Type};
use super::super::widgets::{self, Kind, Role};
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

/// A section heading above its panel, and the space after a panel.
const HEADING: f64 = 34.;
const AFTER: f64 = 18.;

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
        let p = style::current();
        let mac_h = 74.;
        let rows: usize = sections.iter().map(|s| s.steps.len()).sum();
        let doc_h = ROW * rows as f64 + (HEADING + AFTER) * (sections.len() + 1) as f64 + mac_h;
        let (doc, width) = self.scroll_area(view, l.body, doc_h);
        let inner = width - 4.;
        let command_w = (inner * 0.32).clamp(150., 230.).round();
        let text_x = 18. + command_w + 16.;
        let mut y = doc.frame().size.height;
        for section in &sections {
            y -= HEADING;
            widgets::label(
                &doc,
                tr(section.title),
                rect(4., y + 8., inner, 18.),
                Type::Heading,
                p.text,
            );
            let panel_h = ROW * section.steps.len() as f64;
            y -= panel_h;
            card(&doc, rect(2., y, inner, panel_h));
            let mut row_y = y + panel_h;
            for (i, (send, meaning)) in section.steps.iter().enumerate() {
                row_y -= ROW;
                if i > 0 {
                    rule(&doc, rect(16., row_y + ROW, inner - 32., 1.));
                }
                self.command(&doc, send, rect(12., row_y + 8., command_w, 34.));
                widgets::label(
                    &doc,
                    tr(meaning),
                    rect(text_x, row_y + 16., inner - text_x - 14., 18.),
                    Type::Body,
                    p.text,
                );
            }
            y -= AFTER;
        }
        // This Mac: Codex status and the next step, below the phone steps.
        y -= HEADING;
        widgets::label(
            &doc,
            tr("On this Mac"),
            rect(4., y + 8., inner, 18.),
            Type::Heading,
            p.text,
        );
        y -= mac_h;
        card(&doc, rect(2., y, inner, mac_h));
        let ready = check == Status::Ready;
        tile(
            &doc,
            if ready {
                "checkmark.circle.fill"
            } else {
                "exclamationmark.triangle.fill"
            },
            18.,
            y + 19.,
            if ready { Role::Accent } else { Role::Warning },
        );
        let button_w = 140.;
        let text_w = inner - 66. - button_w - 30.;
        widgets::label(
            &doc,
            tr(check.label()),
            rect(66., y + 38., text_w, 20.),
            Type::Name,
            p.text,
        );
        let next = if meta.binding.is_none() {
            tr("Next: pair WeChat on the Conversations page.")
        } else {
            tr(check.guidance())
        };
        widgets::label(
            &doc,
            next,
            rect(66., y + 17., text_w, 17.),
            Type::Caption,
            p.body,
        );
        self.styled_button(
            &doc,
            Kind::Secondary,
            "Check again",
            Some("arrow.clockwise"),
            sel!(checkCodex:),
            rect(inner - button_w - 14., y + 19., button_w, 36.),
            check != Status::Checking,
        );
    }
}
