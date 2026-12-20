//! Conversation timing preferences (Settings → Timing…). Saving never
//! changes access and never restarts running work: a running worker gets
//! the new values on its stdin and applies them from the next use.

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSAccessibility, NSAlert, NSTextField, NSView};

use crate::desktop::macos::window::{caption, rect, text};
use crate::desktop::macos::{ns, tr, Controller, FIRST_BUTTON};
use crate::gateway::timing::{IDLE_MINUTES, MENU_MINUTES, NOTICE_MINUTES, PAGE_SIZE};
use crate::gateway::Timing;

const WIDTH: f64 = 470.;
const ROW: f64 = 34.;

/// Labels and range captions; English keys, translated with `tr`.
const ROWS: [(&str, &str); 4] = [
    ("Conversation idle timeout", "minutes (1–240)"),
    ("Menu and input timeout", "minutes (1–15)"),
    ("Conversations per menu page", "conversations (3–12)"),
    ("Still-working notice after", "minutes (0 = off, 5–120)"),
];

fn values(t: &Timing) -> [u32; 4] {
    [
        t.idle_minutes,
        t.menu_minutes,
        t.page_size,
        t.notice_minutes,
    ]
}

/// Parses the four fields. `None` names nothing: the caller shows the ranges.
pub(in crate::desktop::macos) fn parse(fields: [&str; 4]) -> Option<Timing> {
    let mut v = [0u32; 4];
    for (slot, raw) in v.iter_mut().zip(fields) {
        let raw = raw.trim();
        *slot = if raw.is_empty() {
            None
        } else {
            raw.parse().ok()
        }?;
    }
    let t = Timing {
        idle_minutes: v[0],
        menu_minutes: v[1],
        page_size: v[2],
        notice_minutes: v[3],
    };
    t.valid().then_some(t)
}

impl Controller {
    pub(in crate::desktop::macos) fn edit_timing(&self) {
        let mut shown = self.meta().timing.sanitized();
        loop {
            let (alert, fields) = self.timing_dialog(&shown);
            let choice = self.run_modal(&alert);
            let typed: Vec<String> = fields.iter().map(|f| f.stringValue().to_string()).collect();
            match choice {
                c if c == FIRST_BUTTON => {
                    let Some(timing) = parse([&typed[0], &typed[1], &typed[2], &typed[3]]) else {
                        self.alert(
                            "Check the values",
                            "Use whole numbers within the ranges shown. Enter 0 to turn the notice off.",
                            false,
                        );
                        // Keep what the user typed where it parses.
                        shown = Timing {
                            idle_minutes: typed[0].trim().parse().unwrap_or(shown.idle_minutes),
                            menu_minutes: typed[1].trim().parse().unwrap_or(shown.menu_minutes),
                            page_size: typed[2].trim().parse().unwrap_or(shown.page_size),
                            notice_minutes: typed[3].trim().parse().unwrap_or(shown.notice_minutes),
                        };
                        continue;
                    };
                    self.save_timing(timing);
                    return;
                }
                c if c == FIRST_BUTTON + 2 => {
                    shown = Timing::default();
                    continue;
                }
                _ => return,
            }
        }
    }

    fn save_timing(&self, timing: Timing) {
        let r = self.core().desktop.set_timing(timing);
        if r.is_ok() {
            // A running worker applies them from its next use; no restart.
            let missed = self
                .core_mut()
                .worker
                .as_mut()
                .is_some_and(|w| w.is_running() && !w.send_timing(&timing));
            if missed {
                self.alert(
                    "Saved",
                    "The new timing applies after the next Start.",
                    false,
                );
            }
        }
        self.report(r);
        self.refresh_menu(true);
    }

    fn timing_dialog(&self, t: &Timing) -> (Retained<NSAlert>, Vec<Retained<NSTextField>>) {
        let mtm = self.mtm();
        let height = ROW * ROWS.len() as f64;
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., WIDTH, height));
        let mut fields = Vec::new();
        for (i, ((label, unit), value)) in ROWS.iter().zip(values(t)).enumerate() {
            let y = height - ROW * (i as f64 + 1.) + 5.;
            text(&view, tr(label), rect(0., y + 2., 210., 20.), 13., 0.);
            let field = NSTextField::new(mtm);
            field.setFrame(rect(216., y, 56., 24.));
            field.setStringValue(&ns(&value.to_string()));
            field.setAccessibilityLabel(Some(&ns(label)));
            view.addSubview(&field);
            caption(&view, tr(unit), rect(280., y + 3., WIDTH - 280., 18.));
            fields.push(field);
        }
        let alert = NSAlert::new(mtm);
        alert.setMessageText(&ns("Conversation timing"));
        alert.setInformativeText(&ns("Changes apply to new menus, new selections and the next finished request. Running work continues. Time while a request runs, waits in the queue or waits for approval does not count as idle. Rename confirmations last at most 5 minutes."));
        alert.addButtonWithTitle(&ns("Save"));
        alert.addButtonWithTitle(&ns("Cancel"));
        alert.addButtonWithTitle(&ns("Reset to Defaults"));
        alert.setAccessoryView(Some(&view));
        (alert, fields)
    }
}

/// Defaults and ranges are shared with the gateway; checked here so the
/// captions above never drift from the enforced limits.
const _: () = {
    assert!(IDLE_MINUTES.0 == 1 && IDLE_MINUTES.2 == 240);
    assert!(MENU_MINUTES.0 == 1 && MENU_MINUTES.2 == 15);
    assert!(PAGE_SIZE.0 == 3 && PAGE_SIZE.2 == 12);
    assert!(NOTICE_MINUTES.0 == 5 && NOTICE_MINUTES.2 == 120);
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_parse_within_ranges_only() {
        assert_eq!(parse(["15", "5", "8", "0"]), Some(Timing::default()));
        assert_eq!(
            parse([" 240 ", "15", "12", "120"]).map(|t| t.idle_minutes),
            Some(240)
        );
        for bad in [
            ["0", "5", "8", "0"],
            ["15", "16", "8", "0"],
            ["15", "5", "2", "0"],
            ["15", "5", "8", "3"],
            ["15", "5", "8", ""],
            ["1.5", "5", "8", "0"],
            ["-1", "5", "8", "0"],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}
