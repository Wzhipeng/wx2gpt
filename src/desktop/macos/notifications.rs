//! The local notifications switch. Turning it on needs explicit consent.
//! The worker rechecks the saved switch before every notification, so
//! changing it never restarts the connection or interrupts phone work.

use super::localization::say;
use super::sheet::{Answer, Intent, Sheet, Tone};
use super::Controller;

/// The consent sheet: who can send, what is sent and how it is limited.
fn consent() -> Sheet {
    Sheet::new(say(
        "Allow this Mac to push notices to WeChat?",
        "允许本机推送到微信？",
    ))
    .callout(
        Tone::Warning,
        say(
            "Any program you run can push",
            "当前用户运行的任何程序都可以推送",
        ),
        say(
            "Short filtered text, rate-limited, never retried.",
            "仅简短的过滤文字，有频率限制，失败不重试。",
        ),
    )
    .note(say(
        "Turn off any time in Settings.",
        "可随时在设置中关闭。",
    ))
    .safe(say("Cancel", "取消"))
    .primary(say("Allow Notices", "允许推送"), Intent::Grant)
}

impl Controller {
    pub(super) fn toggle_schedules(&self) {
        let meta = self.meta();
        let Some(binding) = meta.binding.as_ref() else {
            return;
        };
        if !meta.schedules {
            let sheet = Sheet::new(say("Enable daily tasks?", "允许自动运行定时任务？"))
                .callout(
                    Tone::Warning,
                    say("Shared chats keep their permissions", "会沿用原会话权限"),
                    say(
                        "Tasks can run commands or change files without you present. Existing schedules will resume.",
                        "任务可能执行命令或修改文件。已保存的定时任务也会恢复。",
                    ),
                )
                .note(say(
                    "Send “shortcuts” in WeChat to review or delete tasks. Missed runs are skipped.",
                    "在微信发「快捷」查看或删除任务。离线错过的任务不会补跑。",
                ))
                .safe(say("Cancel", "取消"))
                .primary(say("Enable", "开启"), Intent::Grant);
            if self.show(sheet) != Answer::Primary {
                self.refresh_menu(true);
                return;
            }
        }
        let r = self.core().desktop.set_schedules(binding, !meta.schedules);
        self.report(r);
        self.refresh_menu(true);
    }

    pub(super) fn toggle_notifications(&self) {
        let meta = self.meta();
        let enable = !meta.notifications;
        if meta.binding.is_none() || (enable && self.show(consent()) != Answer::Primary) {
            // Redraw the switch from the saved value.
            self.refresh_menu(true);
            return;
        }
        let r = self.core().desktop.set_notifications(enable);
        self.report(r);
        self.refresh_menu(true);
    }
}
