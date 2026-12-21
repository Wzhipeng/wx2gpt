//! Small preferences: this Mac's phone name and the notification limits.
//! A name change reconnects WeChat (the worker reads it at start); limits
//! apply to the next notification without a restart.

use crate::desktop::{self, NotifyPolicy};
use crate::notify::limits::MAX_PER_WINDOW;

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{reconnect_note, too_long, Field, Intent, Invalid, Sheet, Tone};
use crate::desktop::macos::{tr, Controller};
use crate::gateway::config::MAX_LABEL_CHARS as MAC_NAME_CHARS;

/// Quiet-hour choices as minutes since midnight; `None` is off.
pub(in crate::desktop::macos) const QUIET_CHOICES: [Option<(u32, u32)>; 4] = [
    None,
    Some((22 * 60, 7 * 60)),
    Some((23 * 60, 8 * 60)),
    Some((21 * 60, 9 * 60)),
];

fn clock(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// "No quiet hours" or "Quiet 22:00–07:00".
pub(in crate::desktop::macos) fn quiet_label(quiet: Option<(u32, u32)>) -> String {
    match quiet {
        None => tr("No quiet hours").to_owned(),
        Some((a, b)) => format!("{} {}–{}", tr("Quiet"), clock(a), clock(b)),
    }
}

/// "Up to 10 per hour · Quiet 22:00–07:00".
pub(in crate::desktop::macos) fn limits_summary(p: &NotifyPolicy) -> String {
    format!(
        "{} {} {}  ·  {}",
        tr("Up to"),
        p.hourly_cap,
        tr("per hour"),
        quiet_label(p.quiet)
    )
}

/// Checks a typed Mac name: empty for none, otherwise a valid label.
pub(in crate::desktop::macos) fn mac_name(typed: &str) -> Result<Option<String>, Invalid> {
    let label = Some(typed.trim().to_owned()).filter(|l| !l.is_empty());
    match label.as_deref() {
        Some(l) if l.chars().count() > MAC_NAME_CHARS => {
            Err(Invalid::at(0, too_long(MAC_NAME_CHARS)))
        }
        Some(l) if !desktop::valid_label(l) => Err(Invalid::at(
            0,
            say("No slashes, paths or IDs.", "不能包含斜杠、路径或 ID。"),
        )),
        _ => Ok(label),
    }
}

impl Controller {
    /// One step: type the name and save. A running connection reconnects
    /// to show it, which the sheet says before Save.
    pub(in crate::desktop::macos) fn edit_mac_name(&self) {
        let before = self.meta();
        let sheet = Sheet::new(say("Name this Mac", "给这台 Mac 命名"))
            .subtitle(say(
                "Shown in WeChat’s check reply. Leave empty for none.",
                "微信「检查」时显示，留空则不显示。",
            ))
            .field(Field::text(
                say("Name", "名称"),
                before.mac_label.as_deref().unwrap_or_default(),
                MAC_NAME_CHARS,
                say("e.g. Office Mac", "例如：办公室 Mac"),
            ));
        let sheet = if self.worker_running() {
            sheet.note(reconnect_note())
        } else {
            sheet
        };
        let sheet = sheet
            .safe(say("Cancel", "取消"))
            .primary(say("Save Name", "保存名称"), Intent::Confirm);
        let (_, label) = self.form(sheet, |v| mac_name(v.first().map_or("", String::as_str)));
        if let Some(label) = label.filter(|l| *l != before.mac_label) {
            self.apply_access(&before, |store| store.set_mac_label(label.as_deref()));
        }
    }

    pub(in crate::desktop::macos) fn edit_notify_limits(&self) {
        let current = self.meta().notify_policy;
        let caps: Vec<String> = (1..=MAX_PER_WINDOW)
            .map(|n| format!("{} {n} {}", tr("Up to"), tr("per hour")))
            .collect();
        let quiet: Vec<String> = QUIET_CHOICES.iter().map(|q| quiet_label(*q)).collect();
        let shown = QUIET_CHOICES
            .iter()
            .position(|q| *q == current.quiet)
            .unwrap_or(0);
        let defaults = NotifyPolicy::default();
        let default_quiet = QUIET_CHOICES
            .iter()
            .position(|q| *q == defaults.quiet)
            .unwrap_or(0);
        let sheet = Sheet::new(say("Notification limits", "通知限制"))
            .subtitle(say(
                "Applies to the next notice; the connection is not restarted.",
                "对下一条通知生效，不会重新连接。",
            ))
            .field(Field::choice(
                say("Notices per hour", "每小时最多"),
                caps,
                current.hourly_cap.saturating_sub(1) as usize,
                defaults.hourly_cap.saturating_sub(1) as usize,
            ))
            .field(Field::choice(
                say("Quiet hours", "免打扰时段"),
                quiet,
                shown,
                default_quiet,
            ))
            .callout(
                Tone::Info,
                say(
                    "During quiet hours only alerts are sent",
                    "免打扰期间只发送警报",
                ),
                say(
                    "Others are dropped, not sent later.",
                    "其他通知直接丢弃，不会补发。",
                ),
            )
            .safe(say("Cancel", "取消"))
            .primary(say("Save Limits", "保存限制"), Intent::Confirm);
        let (_, policy) = self.form(sheet, |v| {
            let index = |i: usize| v.get(i).and_then(|s| s.parse::<usize>().ok());
            let policy = NotifyPolicy {
                hourly_cap: index(0)
                    .and_then(|i| u32::try_from(i + 1).ok())
                    .ok_or_else(|| Invalid::at(0, say("Choose a limit.", "请选择上限。")))?,
                quiet: index(1)
                    .and_then(|i| QUIET_CHOICES.get(i).copied())
                    .ok_or_else(|| {
                        Invalid::at(1, say("Choose quiet hours.", "请选择免打扰时段。"))
                    })?,
            };
            if policy.valid() {
                Ok(policy)
            } else {
                Err(Invalid::at(0, say("Choose a limit.", "请选择上限。")))
            }
        });
        if let Some(policy) = policy {
            let saved = self.core().desktop.set_notify_policy(policy);
            self.report(saved);
            self.refresh_menu(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_choices_are_valid_policies() {
        for quiet in QUIET_CHOICES {
            let p = NotifyPolicy {
                hourly_cap: 10,
                quiet,
            };
            assert!(p.valid(), "{quiet:?}");
        }
        assert_eq!(clock(22 * 60), "22:00");
        assert_eq!(clock(7 * 60 + 5), "07:05");
    }

    #[test]
    fn mac_names_are_checked_inline() {
        assert_eq!(mac_name("  "), Ok(None));
        assert_eq!(mac_name(" Office "), Ok(Some("Office".into())));
        assert_eq!(mac_name("/Users/x").map_err(|e| e.field), Err(Some(0)));
        assert!(mac_name(&"x".repeat(17)).is_err());
    }
}
