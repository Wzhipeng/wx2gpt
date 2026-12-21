//! Small preferences: this Mac's phone name and the notification limits.
//! A name change reconnects WeChat (the worker reads it at start); limits
//! apply to the next notification without a restart.

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSAlert, NSPopUpButton, NSTextField, NSView};
use objc2_foundation::NSString;

use crate::desktop::{self, NotifyPolicy};
use crate::notify::limits::MAX_PER_WINDOW;

use crate::desktop::macos::{ns, tr, window::rect, Controller, FIRST_BUTTON};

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

impl Controller {
    pub(in crate::desktop::macos) fn edit_mac_name(&self) {
        let before = self.meta();
        let mtm = self.mtm();
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns("Name this Mac"));
        alert.setInformativeText(&ns(
            "Shown when you send 检查 (check) in WeChat, so you can tell your Macs apart. Up to 16 plain characters. Leave empty for none.",
        ));
        alert.addButtonWithTitle(&ns("Save"));
        alert.addButtonWithTitle(&ns("Cancel"));
        let field = NSTextField::new(mtm);
        field.setFrame(rect(0., 0., 260., 24.));
        field.setStringValue(&NSString::from_str(
            before.mac_label.as_deref().unwrap_or_default(),
        ));
        field.setPlaceholderString(Some(&ns("e.g. Office Mac")));
        alert.setAccessoryView(Some(&field));
        if self.run_modal(&alert) != FIRST_BUTTON {
            return;
        }
        let typed = field.stringValue().to_string();
        let label = Some(typed.trim().to_owned()).filter(|l| !l.is_empty());
        if label.as_deref().is_some_and(|l| !desktop::valid_label(l)) {
            self.alert(
                "Choose another name",
                "Use up to 16 plain characters, without paths or IDs.",
                false,
            );
            return;
        }
        if label == before.mac_label {
            return;
        }
        self.change_access(&before, "Rename this Mac?", "", |store| {
            store.set_mac_label(label.as_deref())
        });
    }

    pub(in crate::desktop::macos) fn edit_notify_limits(&self) {
        let current = self.meta().notify_policy;
        let mtm = self.mtm();
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns("Notification limits"));
        alert.setInformativeText(&ns(
            "Repeated notices are combined. During quiet hours only alerts are sent; others are dropped, not delayed.",
        ));
        alert.addButtonWithTitle(&ns("Save"));
        alert.addButtonWithTitle(&ns("Cancel"));
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., 300., 64.));
        let cap = popup(mtm, rect(-3., 34., 306., 28.));
        for n in 1..=MAX_PER_WINDOW {
            cap.addItemWithTitle(&NSString::from_str(&format!(
                "{} {n} {}",
                tr("Up to"),
                tr("per hour")
            )));
        }
        cap.selectItemAtIndex(current.hourly_cap.saturating_sub(1) as isize);
        let quiet = popup(mtm, rect(-3., 0., 306., 28.));
        for choice in QUIET_CHOICES {
            quiet.addItemWithTitle(&NSString::from_str(&quiet_label(choice)));
        }
        let shown = QUIET_CHOICES
            .iter()
            .position(|q| *q == current.quiet)
            .unwrap_or(0);
        quiet.selectItemAtIndex(shown as isize);
        view.addSubview(&cap);
        view.addSubview(&quiet);
        alert.setAccessoryView(Some(&view));
        if self.run_modal(&alert) != FIRST_BUTTON {
            return;
        }
        let policy = NotifyPolicy {
            hourly_cap: u32::try_from(cap.indexOfSelectedItem() + 1).unwrap_or(current.hourly_cap),
            quiet: usize::try_from(quiet.indexOfSelectedItem())
                .ok()
                .and_then(|i| QUIET_CHOICES.get(i).copied())
                .unwrap_or(current.quiet),
        };
        let saved = self.core().desktop.set_notify_policy(policy);
        self.report(saved);
        self.refresh_menu(true);
    }
}

fn popup(mtm: objc2::MainThreadMarker, frame: objc2_foundation::NSRect) -> Retained<NSPopUpButton> {
    NSPopUpButton::initWithFrame_pullsDown(mtm.alloc(), frame, false)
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
}
