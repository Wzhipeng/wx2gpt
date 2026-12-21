//! Settings, grouped: this Mac, WeChat (including timing and local
//! notifications), then the pairing itself, kept apart at the end.

use objc2::runtime::Sel;
use objc2::sel;
use objc2_app_kit::{NSColor, NSView};

use super::super::controls::{caption, paragraph, rect, rule, text, tile};
use super::super::layout::Layout;
use crate::desktop::macos::settings::preferences::limits_summary;
use crate::desktop::macos::{localization, tr, Controller};
use crate::desktop::Profile;
use crate::gateway::Timing;

/// A safe, local example for automation: a dry run that sends nothing.
pub(in crate::desktop::macos) const NOTIFY_EXAMPLE: &str = "printf 'Nightly backup finished\\n' | /Applications/wx2gpt.app/Contents/MacOS/wx2gpt notify --stdin --source Backup --dry-run";
pub(super) const NOTIFY_COPY_TAG: isize = 7001;

const ROW: f64 = 58.;
const GROUP: f64 = 34.;

enum Item {
    Group(&'static str),
    Switch {
        icon: &'static str,
        title: &'static str,
        hint: String,
        action: Sel,
        on: bool,
        enabled: bool,
    },
    Button {
        icon: &'static str,
        title: &'static str,
        hint: String,
        label: &'static str,
        action: Sel,
        tag: isize,
    },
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
            s.push_str(&format!(" · notice {n} min"));
        }
        s
    } else {
        let mut s = format!(
            "空闲 {} 分钟 · 菜单 {} 分钟 · 每页 {} 个",
            t.idle_minutes, t.menu_minutes, t.page_size
        );
        if let Some(n) = notice {
            s.push_str(&format!(" · {n} 分钟提醒"));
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
        let paired = profile.binding.is_some();
        self.header(
            view,
            l,
            tr("Settings"),
            tr("Saved on this Mac. Changing access restarts the connection."),
            &[],
        );
        let mut items = Vec::new();
        if profile.dispatch_paused {
            items.push(Item::Group("Forwarding paused"));
            items.push(Item::Button {
                icon: "pause.circle",
                title: "Paused from WeChat",
                hint: tr("Messages are not forwarded until you resume here.").to_owned(),
                label: "Resume forwarding",
                action: sel!(resumeForwarding:),
                tag: 0,
            });
        }
        items.extend([
            Item::Group("This Mac"),
            Item::Switch {
                icon: "person.crop.circle",
                title: "Open wx2gpt at login",
                hint: tr("Launch the app when you sign in to your Mac.").to_owned(),
                action: sel!(toggleLogin:),
                on: login,
                enabled: true,
            },
            Item::Switch {
                icon: "bolt.fill",
                title: "Connect automatically when wx2gpt opens",
                hint: tr("Pair first. Enable both switches to connect after login.").to_owned(),
                action: sel!(toggleAutoStart:),
                on: profile.auto_start,
                enabled: paired,
            },
            Item::Switch {
                icon: "powerplug.fill",
                title: "Keep Mac awake on power adapter",
                hint: tr("Allows display sleep and locking. Leave the lid open.").to_owned(),
                action: sel!(toggleKeepAwake:),
                on: profile.keep_awake,
                enabled: true,
            },
            Item::Button {
                icon: "laptopcomputer",
                title: "Name on the phone",
                hint: profile
                    .mac_label
                    .clone()
                    .unwrap_or_else(|| tr("Not set. Shown by 检查 (check).").to_owned()),
                label: "Change…",
                action: sel!(editMacName:),
                tag: 0,
            },
            Item::Group("WeChat"),
            Item::Switch {
                icon: "character.bubble",
                title: "WeChat replies in English",
                hint: tr("Off: menus and replies on the phone use Simplified Chinese.").to_owned(),
                action: sel!(togglePhoneLanguage:),
                on: profile.phone_english,
                enabled: true,
            },
            Item::Button {
                icon: "timer",
                title: "Conversation timing",
                hint: timing_summary(&profile.timing),
                label: "Change…",
                action: sel!(editTiming:),
                tag: 0,
            },
            Item::Switch {
                icon: "bell.badge",
                title: "Local notifications",
                hint: tr("Let scripts on this Mac push short notices to your WeChat.").to_owned(),
                action: sel!(toggleNotifications:),
                on: profile.notifications,
                enabled: paired,
            },
        ]);
        if profile.notifications {
            items.push(Item::Button {
                icon: "bell.slash",
                title: "Notification limits",
                hint: limits_summary(&profile.notify_policy),
                label: "Change…",
                action: sel!(editNotifyLimits:),
                tag: 0,
            });
            items.push(Item::Button {
                icon: "terminal",
                title: "Test from Terminal",
                hint: tr("A dry run checks a sample text and sends nothing.").to_owned(),
                label: "Copy Example",
                action: sel!(copyCommand:),
                tag: NOTIFY_COPY_TAG,
            });
        }
        if paired {
            items.push(Item::Group("Pairing"));
        }
        let forget_h = if paired { 70. } else { 0. };
        let doc_h: f64 = items
            .iter()
            .map(|i| match i {
                Item::Group(_) => GROUP,
                _ => ROW,
            })
            .sum::<f64>()
            + forget_h
            + 8.;
        let (doc, width) = self.scroll_list(view, l.body, doc_h);
        let mut y = doc.frame().size.height - 4.;
        let control_x = width - 18.;
        let text_x = 66.;
        let mut first_in_group = true;
        for item in &items {
            match item {
                Item::Group(title) => {
                    y -= GROUP;
                    caption(&doc, tr(title), rect(18., y + 6., width - 36., 18.))
                        .setTextColor(Some(&NSColor::secondaryLabelColor()));
                    first_in_group = true;
                }
                Item::Switch {
                    icon,
                    title,
                    hint,
                    action,
                    on,
                    enabled,
                } => {
                    y -= ROW;
                    if !first_in_group {
                        rule(&doc, rect(text_x, y + ROW, width - text_x - 14., 1.));
                    }
                    first_in_group = false;
                    let text_w = control_x - 42. - 14. - text_x;
                    tile(&doc, icon, 18., y + 11., &NSColor::systemMintColor());
                    text(
                        &doc,
                        tr(title),
                        rect(text_x, y + 30., text_w, 20.),
                        13.5,
                        0.26,
                    );
                    caption(&doc, hint, rect(text_x, y + 10., text_w, 18.));
                    self.switch(
                        &doc,
                        (control_x - 42., y + 17.),
                        title,
                        *action,
                        *enabled,
                        *on,
                    );
                }
                Item::Button {
                    icon,
                    title,
                    hint,
                    label,
                    action,
                    tag,
                } => {
                    y -= ROW;
                    if !first_in_group {
                        rule(&doc, rect(text_x, y + ROW, width - text_x - 14., 1.));
                    }
                    first_in_group = false;
                    let button_w = 140.;
                    let text_w = control_x - button_w - 14. - text_x;
                    tile(&doc, icon, 18., y + 11., &NSColor::systemMintColor());
                    text(
                        &doc,
                        tr(title),
                        rect(text_x, y + 30., text_w, 20.),
                        13.5,
                        0.26,
                    );
                    caption(&doc, hint, rect(text_x, y + 10., text_w, 18.));
                    let button = self.button(
                        &doc,
                        label,
                        *action,
                        rect(control_x - button_w + 4., y + 14., button_w, 30.),
                        true,
                    );
                    button.setTag(*tag);
                }
            }
        }
        if paired {
            y -= forget_h;
            let button_w = 150.;
            paragraph(
                &doc,
                tr("Forgetting removes this pairing and all conversation grants."),
                rect(18., y + 18., control_x - button_w - 30., 36.),
            );
            let forget = self.button(
                &doc,
                "Forget Pairing…",
                sel!(forget:),
                rect(control_x - button_w + 4., y + 22., button_w, 30.),
                true,
            );
            forget.setHasDestructiveAction(true);
        }
    }
}
