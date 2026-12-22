//! Conversation timing preferences (Settings → Timing…). Saving never
//! changes access and never restarts running work: a running worker gets
//! the new values on its stdin and applies them from the next use.
//!
//! Every field shows its unit; a value out of range is named under its own
//! field. Reset puts the defaults into the form only: nothing is saved
//! until Save.

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Field, Intent, Invalid, Sheet, Tone};
use crate::desktop::macos::Controller;
use crate::gateway::timing::{IDLE_MINUTES, MENU_MINUTES, NOTICE_MINUTES, PAGE_SIZE};
use crate::gateway::Timing;

/// One timing field: English and Chinese label and unit, the range as
/// (low, default, high), and whether 0 turns it off.
struct Row {
    label: (&'static str, &'static str),
    unit: (&'static str, &'static str),
    range: (u32, u32, u32),
    zero_off: bool,
}

const ROWS: [Row; 4] = [
    Row {
        label: ("Idle timeout", "空闲超时"),
        unit: ("min", "分钟"),
        range: IDLE_MINUTES,
        zero_off: false,
    },
    Row {
        label: ("Menu expires", "菜单有效期"),
        unit: ("min", "分钟"),
        range: MENU_MINUTES,
        zero_off: false,
    },
    Row {
        label: ("Chats per page", "每页会话"),
        unit: ("chats", "个"),
        range: PAGE_SIZE,
        zero_off: false,
    },
    Row {
        label: ("Progress interval", "进度提醒间隔"),
        unit: ("min", "分钟"),
        range: NOTICE_MINUTES,
        zero_off: true,
    },
];

fn values(t: &Timing) -> [u32; 4] {
    [
        t.idle_minutes,
        t.menu_minutes,
        t.page_size,
        t.notice_minutes,
    ]
}

/// The unit beside the field, with the off value where there is one.
fn unit_text(row: &Row) -> String {
    let unit = say(row.unit.0, row.unit.1);
    if row.zero_off {
        format!("{unit}{}", say(", 0 = off", "，0 关闭"))
    } else {
        unit.to_owned()
    }
}

/// "1–240 min", or "0 (off) or 2–120 min".
fn range_text(row: &Row) -> String {
    let (lo, _, hi) = row.range;
    let span = format!("{lo}–{hi} {}", say(row.unit.0, row.unit.1));
    if row.zero_off {
        format!("{}{span}", say("0 (off) or ", "0（关闭）或 "))
    } else {
        span
    }
}

/// Reads the four fields. The first one that is not a whole number in its
/// range is named, with what it accepts.
pub(in crate::desktop::macos) fn check(fields: &[String]) -> Result<Timing, Invalid> {
    let mut v = [0u32; 4];
    for (i, row) in ROWS.iter().enumerate() {
        let raw = fields.get(i).map_or("", |s| s.trim());
        let (lo, _, hi) = row.range;
        let ok = raw
            .parse::<u32>()
            .ok()
            .filter(|n| (lo..=hi).contains(n) || (row.zero_off && *n == 0));
        v[i] = ok.ok_or_else(|| {
            Invalid::at(
                i,
                format!(
                    "{} {}",
                    say("Whole number:", "请输入整数："),
                    range_text(row)
                ),
            )
        })?;
    }
    let t = Timing {
        idle_minutes: v[0],
        menu_minutes: v[1],
        page_size: v[2],
        notice_minutes: v[3],
    };
    // The ranges above are the gateway's own, so this always holds.
    t.valid().then_some(t).ok_or(Invalid {
        field: None,
        why: say("These values cannot be saved.", "这些值无法保存。").to_owned(),
    })
}

impl Controller {
    pub(in crate::desktop::macos) fn edit_timing(&self) {
        let shown = values(&self.meta().timing.sanitized());
        let defaults = values(&Timing::default());
        let mut sheet = Sheet::new(say("Conversation timing", "会话时间设置")).subtitle(say(
            "Applies from the next use. Running tasks continue.",
            "下次使用时生效，运行中的任务不受影响。",
        ));
        for ((row, value), default) in ROWS.iter().zip(shown).zip(defaults) {
            sheet = sheet.field(Field::number(
                say(row.label.0, row.label.1),
                value,
                default,
                &unit_text(row),
            ));
        }
        let ranges: Vec<String> = ROWS
            .iter()
            .zip(defaults)
            .map(|(row, d)| {
                format!(
                    "{}: {}  ({} {d})",
                    say(row.label.0, row.label.1),
                    range_text(row),
                    say("default", "默认")
                )
            })
            .collect();
        let sheet = sheet
            .note(say(
                "Active tasks send updates at this interval. Running, queued and approval time does not count as idle.",
                "任务未结束时按间隔提醒。运行、排队和等待审批都不计入空闲时间。",
            ))
            .details(say("Allowed values", "取值范围"), ranges)
            .reset(say("Reset to Defaults", "恢复默认值"))
            .safe(say("Cancel", "取消"))
            .primary(say("Save Settings", "保存设置"), Intent::Confirm);
        if let (_, Some(timing)) = self.form(sheet, check) {
            self.save_timing(timing);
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
                self.inform(
                    Tone::Ok,
                    say("Timing saved", "时间设置已保存"),
                    say("Not applied to this connection", "本次连接未应用"),
                    say("Applies after the next Start.", "下次开始连接后生效。"),
                );
            }
        }
        self.report(r);
        self.refresh_menu(true);
    }
}

/// Defaults and ranges are shared with the gateway; checked here so the
/// texts above never drift from the enforced limits.
const _: () = {
    assert!(IDLE_MINUTES.0 == 1 && IDLE_MINUTES.2 == 240);
    assert!(MENU_MINUTES.0 == 1 && MENU_MINUTES.2 == 15);
    assert!(PAGE_SIZE.0 == 3 && PAGE_SIZE.2 == 12);
    assert!(NOTICE_MINUTES.0 == 2 && NOTICE_MINUTES.2 == 120);
};

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(v: [&str; 4]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn fields_parse_within_ranges_only() {
        assert_eq!(check(&typed(["15", "5", "8", "2"])), Ok(Timing::default()));
        assert_eq!(
            check(&typed([" 240 ", "15", "12", "120"])).map(|t| t.idle_minutes),
            Ok(240)
        );
        for (bad, field) in [
            (["0", "5", "8", "0"], 0),
            (["15", "16", "8", "0"], 1),
            (["15", "5", "2", "0"], 2),
            (["15", "5", "8", "1"], 3),
            (["15", "5", "8", ""], 3),
            (["1.5", "5", "8", "0"], 0),
            (["-1", "5", "8", "0"], 0),
        ] {
            assert_eq!(
                check(&typed(bad)).map_err(|e| e.field),
                Err(Some(field)),
                "{bad:?}"
            );
        }
        assert!(check(&[]).is_err(), "missing fields never save");
    }

    #[test]
    fn the_form_starts_from_the_saved_values_and_resets_to_defaults() {
        assert_eq!(values(&Timing::default()), [15, 5, 8, 2]);
        assert_eq!(ROWS.len(), values(&Timing::default()).len());
        assert!(range_text(&ROWS[3]).contains("120"));
        assert!(unit_text(&ROWS[3]).contains('0'), "the off value is shown");
        assert_eq!(unit_text(&ROWS[0]), say("min", "分钟"));
    }
}
