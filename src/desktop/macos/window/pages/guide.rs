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
use crate::desktop::macos::localization::say;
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
    let phone = |zh: &str, en: &str| if meta.phone_english { en } else { zh }.to_owned();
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
        None => phone("切换", "switch"),
    };
    let alias = shared.map_or(SAFE_ALIAS, |(alias, _)| alias);
    [
        Section {
            title: "Everyday",
            steps: vec![
                (phone("切换", "switch"), "Pick a chat by number."),
                (switch_to, "Switch while a task runs."),
                (phone("只问", "ask once"), "Ask another chat once."),
            ],
        },
        Section {
            title: "Ways out",
            steps: vec![
                (phone("取消", "cancel"), "Close a menu. Tasks keep running."),
                (phone("退出", "exit"), "Back to the default chat."),
                (
                    phone("任务", "tasks"),
                    "See progress and retrieve a shared chat’s answer.",
                ),
                (phone("暂停", "pause"), "Pause all. Resume on this Mac."),
            ],
        },
        Section {
            title: "How long things are kept",
            steps: vec![
                (phone("收藏", "favorite"), "Save the current chat."),
                (phone("常用", "favorites"), "Favorites, kept until restart."),
                (phone("今日", "today"), "Daily summary since launch."),
                (
                    phone("今日消息", "dot inbox"),
                    "Dot excerpts, cleared at midnight.",
                ),
            ],
        },
        Section {
            title: "Advanced",
            steps: vec![
                (
                    phone("快捷", "shortcuts"),
                    "Save commands or schedule daily work.",
                ),
                (
                    phone("取回", "result"),
                    "Retrieve the last answer in a shared chat.",
                ),
                (format!("/use {alias}"), "Switch by alias."),
                (
                    format!("/ask {SAFE_ALIAS} {}", phone("回复 OK", "Reply OK")),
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
        // The commands follow the phone's language, which is separate from
        // this window's; the subtitle names it so the two are not confused.
        let language = if meta.phone_english {
            "English"
        } else {
            "中文"
        };
        let subtitle = format!(
            "{} · {language}. {}",
            say("WeChat command language", "微信指令语言"),
            say(
                "Click a command to copy it; change the language in Settings.",
                "点击指令即可拷贝；可在「设置」中更改语言。",
            )
        );
        self.header(view, l, tr("Guide"), &subtitle, &[]);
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
                // Centred on the command beside it, one line or two.
                widgets::wrapping_centered(
                    &doc,
                    tr(meaning),
                    rect(text_x, row_y + 7., inner - text_x - 14., 36.),
                    Type::Body,
                    p.text,
                    2,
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
        widgets::wrapping(
            &doc,
            next,
            rect(66., y + 6., text_w, 30.),
            Type::Caption,
            p.body,
            2,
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
