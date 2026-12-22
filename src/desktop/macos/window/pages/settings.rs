//! Settings, grouped: this Mac, WeChat (including timing and local
//! notifications), then the pairing itself, kept apart at the end.

use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSView};

use super::super::controls::{button_width, card, rect, rule, symbol, text_height};
use super::super::layout::Layout;
use super::super::style::{self, Type};
use super::super::widgets::{self, Kind};
use crate::desktop::macos::settings::chat;
use crate::desktop::macos::settings::preferences::limits_summary;
use crate::desktop::macos::{localization, tr, Controller};
use crate::desktop::{ChatMode, Profile};
use crate::gateway::Timing;

/// A safe, local example for automation: a dry run that sends nothing.
pub(super) const NOTIFY_EXAMPLE: &str = "printf 'Nightly backup finished\\n' | /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source Backup --dry-run";

const ROW: f64 = 60.;
/// A group heading above its panel.
const HEADING: f64 = 34.;
/// Space after a panel.
const AFTER: f64 = 18.;

/// One settings row: a glyph, a title, a hint and one control.
struct Row {
    icon: &'static str,
    title: &'static str,
    hint: String,
    control: Control,
}

enum Control {
    Switch {
        action: Sel,
        on: bool,
        enabled: bool,
    },
    /// The current value; clicking opens its editor.
    Value { value: String, action: Sel },
    /// A button of a kind with a localized title; `copy` registers a value.
    Button {
        kind: Kind,
        title: &'static str,
        symbol: Option<&'static str>,
        action: Sel,
        copy: Option<&'static str>,
    },
}

/// A titled panel of rows.
struct Group {
    title: &'static str,
    rows: Vec<Row>,
}

fn timing_summary(t: &Timing) -> String {
    let notice = if t.notice_minutes == 0 {
        None
    } else {
        Some(t.notice_minutes)
    };
    if localization::english() {
        let mut s = format!(
            "Idle {} min · menus {} min · {} per page",
            t.idle_minutes, t.menu_minutes, t.page_size
        );
        if let Some(n) = notice {
            s.push_str(&format!(" · every {n} min"));
        }
        s
    } else {
        let mut s = format!(
            "空闲 {} 分钟 · 菜单 {} 分钟 · 每页 {} 个",
            t.idle_minutes, t.menu_minutes, t.page_size
        );
        if let Some(n) = notice {
            s.push_str(&format!(" · 每 {n} 分钟提醒"));
        }
        s
    }
}

impl Controller {
    pub(in crate::desktop::macos) fn settings_page(
        &self,
        view: &NSView,
        l: &Layout,
        profile: &Profile,
        login: bool,
        _running: bool,
    ) {
        self.header(
            view,
            l,
            tr("Settings"),
            tr("Saved on this Mac. Changing access restarts the connection."),
            &[],
        );
        let groups = groups(profile, login);
        let note = self.ivars().ui.borrow().settings_note.clone();
        let full = l.body.w - 4.;
        let note_h = note.as_ref().map_or(0., |n| {
            text_height(self.mtm(), n, Type::Body, full - 64.).max(18.) + 28. + AFTER
        });
        let heights: Vec<Vec<f64>> = groups
            .iter()
            .map(|g| g.rows.iter().map(|r| self.row_height(r, full)).collect())
            .collect();
        let doc_h: f64 = note_h
            + heights
                .iter()
                .map(|rows| HEADING + rows.iter().sum::<f64>() + AFTER)
                .sum::<f64>();
        let (doc, width) = self.scroll_area(view, l.body, doc_h);
        let p = style::current();
        let mut y = doc.frame().size.height;
        let inner = width - 4.;
        if let Some(note) = note {
            let h = note_h - AFTER;
            y -= h;
            widgets::surface(
                &doc,
                rect(2., y, inner, h),
                widgets::Fill::Caution,
                style::SURFACE_RADIUS,
            );
            symbol(
                &doc,
                "exclamationmark.triangle.fill",
                rect(16., y + h - 34., 20., 20.),
                13.,
                &style::color(p.warning),
            );
            widgets::wrapping(
                &doc,
                &note,
                rect(48., y + 14., inner - 64., h - 28.),
                Type::Body,
                p.text,
                0,
            );
            y -= AFTER;
        }
        for (group, rows) in groups.iter().zip(&heights) {
            y -= HEADING;
            widgets::label(
                &doc,
                tr(group.title),
                rect(4., y + 8., inner, 18.),
                Type::Heading,
                p.text,
            );
            let panel_h: f64 = rows.iter().sum();
            y -= panel_h;
            card(&doc, rect(2., y, inner, panel_h));
            let mut row_y = y + panel_h;
            for (i, (row, h)) in group.rows.iter().zip(rows).enumerate() {
                row_y -= h;
                if i > 0 {
                    rule(&doc, rect(54., row_y + h, inner - 70., 1.));
                }
                self.settings_row(&doc, row, row_y, *h, inner);
            }
            y -= AFTER;
        }
    }

    /// Room for the title and the hint wrapped beside the control: hints
    /// wrap instead of being cut in a narrow window.
    fn row_height(&self, row: &Row, width: f64) -> f64 {
        let hint = text_height(self.mtm(), &row.hint, Type::Caption, text_width(row, width));
        (ROW - 17. + hint).clamp(ROW, ROW + 34.)
    }

    fn settings_row(&self, doc: &NSView, row: &Row, y: f64, h: f64, width: f64) {
        let p = style::current();
        let control_w = control_width(row);
        let right = width - 16.;
        let text_x = 54.;
        let text_w = text_width(row, width);
        let top = y + h;
        symbol(
            doc,
            row.icon,
            rect(18., top - 41., 22., 22.),
            14.,
            &style::color(p.body),
        );
        widgets::label(
            doc,
            tr(row.title),
            rect(text_x, top - 29., text_w, 20.),
            Type::Name,
            p.text,
        )
        .setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize_weight(
            13.5, 0.3,
        )));
        widgets::wrapping(
            doc,
            &row.hint,
            rect(text_x, y + 11., text_w, h - 42.),
            Type::Caption,
            p.body,
            3,
        );
        let mid = y + h / 2.;
        match &row.control {
            Control::Switch {
                action,
                on,
                enabled,
            } => {
                self.switch(
                    doc,
                    (right - 42., mid - 12.),
                    row.title,
                    *action,
                    *enabled,
                    *on,
                );
            }
            Control::Value { value, action } => {
                let button = self.styled_button(
                    doc,
                    Kind::Value,
                    value,
                    Some("chevron.right"),
                    *action,
                    rect(right - control_w, mid - 17., control_w, 34.),
                    true,
                );
                button.setAccessibilityLabel(Some(&objc2_foundation::NSString::from_str(
                    &format!("{}: {}", tr(row.title), value),
                )));
            }
            Control::Button {
                kind,
                title,
                symbol,
                action,
                copy,
            } => {
                let button = self.styled_button(
                    doc,
                    *kind,
                    title,
                    *symbol,
                    *action,
                    rect(right - control_w, mid - 18., control_w, 36.),
                    true,
                );
                if let Some(value) = copy {
                    button.setTag(self.copy_tag(value));
                }
            }
        }
    }
}

fn control_width(row: &Row) -> f64 {
    match &row.control {
        Control::Switch { .. } => 44.,
        Control::Value { value, .. } => (value.chars().count() as f64 * 8. + 44.).clamp(70., 190.),
        Control::Button { title, symbol, .. } => button_width(title, symbol.is_some()),
    }
}

/// The width left for a row's title and hint beside its control.
fn text_width(row: &Row, width: f64) -> f64 {
    (width - 16. - control_width(row) - 16. - 54.).max(80.)
}

/// Every settings group, in order. Only rows that apply are present.
fn groups(profile: &Profile, login: bool) -> Vec<Group> {
    let paired = profile.binding.is_some();
    let mut groups = Vec::new();
    if profile.dispatch_paused {
        groups.push(Group {
            title: "Forwarding paused",
            rows: vec![Row {
                icon: "pause.circle",
                title: "Paused from WeChat",
                hint: tr("Messages are not forwarded until you resume here.").to_owned(),
                control: Control::Button {
                    kind: Kind::Primary,
                    title: "Resume forwarding",
                    symbol: Some("play.fill"),
                    action: sel!(resumeForwarding:),
                    copy: None,
                },
            }],
        });
    }
    groups.push(Group {
        title: "Startup and connection",
        rows: vec![
            Row {
                icon: "checkmark.circle",
                title: "Before you leave",
                hint: tr("Check WeChat, Codex, shared access and power.").to_owned(),
                control: Control::Button {
                    kind: Kind::Secondary,
                    title: "Run check",
                    symbol: Some("stethoscope"),
                    action: sel!(preflight:),
                    copy: None,
                },
            },
            Row {
                icon: "power",
                title: "Open wx2gpt at login",
                hint: tr("Runs in the menu bar after you sign in.").to_owned(),
                control: Control::Switch {
                    action: sel!(toggleLogin:),
                    on: login,
                    enabled: true,
                },
            },
            Row {
                icon: "arrow.triangle.2.circlepath",
                title: "Connect automatically when wx2gpt opens",
                hint: tr("Connects when WeChat is paired.").to_owned(),
                control: Control::Switch {
                    action: sel!(toggleAutoStart:),
                    on: profile.auto_start,
                    enabled: paired,
                },
            },
            Row {
                icon: "bolt",
                title: "Keep Mac awake on power adapter",
                hint: tr("Works locked or with the display off. Closing the lid may sleep.")
                    .to_owned(),
                control: Control::Switch {
                    action: sel!(toggleKeepAwake:),
                    on: profile.keep_awake,
                    enabled: true,
                },
            },
        ],
    });
    let chat_mode = profile
        .binding
        .as_ref()
        .map_or(ChatMode::ReadOnly, |b| b.chat_mode());
    groups.push(Group {
        title: "WeChat",
        rows: vec![
            Row {
                icon: "person.badge.key",
                title: "Default chat",
                hint: chat::mode_scope(chat_mode).to_owned(),
                control: Control::Value {
                    value: chat::mode_title(chat_mode).to_owned(),
                    action: sel!(editChatMode:),
                },
            },
            Row {
                icon: "checkmark.shield",
                title: "Approve on the phone",
                hint: tr("Follow Codex only. Review commands that need approval.").to_owned(),
                control: Control::Switch {
                    action: sel!(togglePhoneApprovals:),
                    on: profile.approvals_on_phone(),
                    enabled: paired && chat_mode == ChatMode::FollowCodex,
                },
            },
            Row {
                icon: "laptopcomputer",
                title: "Name on the phone",
                hint: tr("Shown when you send 检查 (check).").to_owned(),
                control: Control::Value {
                    value: profile
                        .mac_label
                        .clone()
                        .unwrap_or_else(|| tr("Not set").to_owned()),
                    action: sel!(editMacName:),
                },
            },
            Row {
                icon: "globe",
                title: "WeChat replies in English",
                hint: tr("Off: Simplified Chinese. This window's language is separate.").to_owned(),
                control: Control::Switch {
                    action: sel!(togglePhoneLanguage:),
                    on: profile.phone_english,
                    enabled: true,
                },
            },
            Row {
                icon: "clock",
                title: "Conversation timing",
                hint: timing_summary(&profile.timing),
                control: Control::Value {
                    value: tr("Edit").to_owned(),
                    action: sel!(editTiming:),
                },
            },
        ],
    });
    groups.push(Group {
        title: "Automation",
        rows: vec![Row {
            icon: "calendar.badge.clock",
            title: "Daily tasks",
            hint: tr("In WeChat, send shortcuts to manage daily runs in shared chats.").to_owned(),
            control: Control::Switch {
                action: sel!(toggleSchedules:),
                on: profile.schedules,
                enabled: paired,
            },
        }],
    });
    let mut notify = vec![Row {
        icon: "bell",
        title: "Local notifications",
        hint: tr("Let scripts on this Mac push short notices to your WeChat.").to_owned(),
        control: Control::Switch {
            action: sel!(toggleNotifications:),
            on: profile.notifications,
            enabled: paired,
        },
    }];
    if profile.notifications {
        notify.push(Row {
            icon: "moon",
            title: "Notification limits",
            hint: limits_summary(&profile.notify_policy),
            control: Control::Value {
                value: tr("Edit").to_owned(),
                action: sel!(editNotifyLimits:),
            },
        });
        notify.push(Row {
            icon: "terminal",
            title: "Test from Terminal",
            hint: tr("A dry run checks a sample text and sends nothing.").to_owned(),
            control: Control::Button {
                kind: Kind::Link,
                title: "Copy Example",
                symbol: Some("doc.on.doc"),
                action: sel!(copyCommand:),
                copy: Some(NOTIFY_EXAMPLE),
            },
        });
    }
    groups.push(Group {
        title: "Notifications",
        rows: notify,
    });
    groups.push(Group {
        title: "Updates",
        rows: vec![Row {
            icon: "arrow.down.circle",
            title: "wx2gpt",
            hint: format!("{} {}", tr("Version"), env!("CARGO_PKG_VERSION")),
            control: Control::Button {
                kind: Kind::Secondary,
                title: "Check for updates",
                symbol: None,
                action: sel!(checkUpdates:),
                copy: None,
            },
        }],
    });
    if paired {
        groups.push(Group {
            title: "Pairing",
            rows: vec![Row {
                icon: "qrcode",
                title: "Forget Pairing",
                hint: tr("Removes this pairing and all conversation grants.").to_owned(),
                control: Control::Button {
                    kind: Kind::Danger,
                    title: "Forget Pairing…",
                    symbol: None,
                    action: sel!(forget:),
                    copy: None,
                },
            }],
        });
    }
    groups
}
