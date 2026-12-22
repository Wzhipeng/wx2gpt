//! One local check. Never send a test prompt or request a login.
use super::readiness::{account_status, Status};
use crate::codex::{self, projects::account_tag};
use crate::desktop::{
    macos::{say, tr, Answer, Controller, Health, Intent, Sheet, Tone, Worker},
    Profile,
};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::NSString;
use serde_json::json;
use std::{path::Path, process::Command, sync::mpsc, time::Duration};

pub(in crate::desktop::macos) struct Report {
    profile: Profile,
    codex: Status,
    ac: bool,
    issues: usize,
}

fn inspect(profile: Profile) -> Report {
    let ac = Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .env_clear()
        .output()
        .is_ok_and(|o| {
            o.status.success() && String::from_utf8_lossy(&o.stdout).contains("'AC Power'")
        });
    let mut codex = Status::Missing;
    let mut tag = None;
    if Path::new(codex::CODEX_BIN).is_file() {
        codex = Status::Unavailable;
        if let Ok(c) = codex::Connection::spawn(false) {
            if let Ok(reply) = c.call(
                "account/read",
                json!({"refreshToken":false}),
                Duration::from_secs(8),
            ) {
                codex = account_status(&reply);
                tag = account_tag(&reply);
            }
        }
    }
    let chats = profile
        .active_grants()
        .iter()
        .filter(|g| !g.needs_review() && g.codex_account == tag && Path::new(&g.cwd).is_dir())
        .count();
    let projects = profile
        .active_project_grants()
        .iter()
        .filter(|g| Some(&g.codex_account) == tag.as_ref() && Path::new(&g.root).is_dir())
        .count();
    let issues =
        (profile.grants.len() + profile.project_grants.len()).saturating_sub(chats + projects);
    Report {
        profile,
        codex,
        ac,
        issues,
    }
}

impl Controller {
    pub(in crate::desktop::macos) fn start_preflight(&self) {
        if self.core().preflight.is_some() {
            return;
        }
        let profile = self.meta();
        let (tx, rx) = mpsc::channel();
        self.core_mut().preflight = Some(rx);
        self.core_mut().notice = Some("Checking this Mac…".to_owned());
        self.refresh_menu(true);
        std::thread::spawn(move || {
            let _ = tx.send(inspect(profile));
        });
    }
    pub(in crate::desktop::macos) fn finish_preflight(&self) {
        let result = self.core().preflight.as_ref().map(|rx| rx.try_recv());
        if matches!(result, None | Some(Err(mpsc::TryRecvError::Empty))) {
            return;
        }
        self.core_mut().preflight = None;
        self.core_mut().notice = None;
        self.refresh_menu(true);
        let Some(Ok(r)) = result else {
            return self.inform(
                Tone::Warning,
                tr("Before you leave"),
                tr("Check again"),
                tr("Open or update ChatGPT, confirm Codex works and try again."),
            );
        };
        if r.profile != self.meta() {
            return self.start_preflight();
        }
        let health = self.health().unwrap_or(Health::Stopped);
        let awake = r.profile.keep_awake
            && self
                .core_mut()
                .worker
                .as_mut()
                .is_some_and(Worker::awake_active);
        if self.show(r.sheet(health, awake)) == Answer::Primary {
            let board = NSPasteboard::generalPasteboard();
            let summary = NSString::from_str(&r.diagnostics(health, awake));
            board.clearContents();
            if !board.setString_forType(&summary, unsafe { NSPasteboardTypeString }) {
                self.inform(
                    Tone::Warning,
                    tr("Before you leave"),
                    say("Could not copy", "无法拷贝"),
                    say("Run the check and try again.", "请重新检查后再试。"),
                );
            }
        }
    }
}

impl Report {
    // Allowlist only. Never serialize the profile, the account reply or logs.
    fn diagnostics(&self, health: Health, awake: bool) -> String {
        format!(
            "wx2gpt {}\nWeChat: {}\nCodex: {}\nPaused: {}\nAccess issues: {}\nAC: {}\nSleep prevention: {}",
            env!("CARGO_PKG_VERSION"),
            if self.profile.binding.is_some() { health.label() } else { "Not paired" },
            self.codex.label(),
            self.profile.dispatch_paused,
            self.issues,
            self.ac,
            awake,
        )
    }

    fn sheet(&self, health: Health, awake: bool) -> Sheet {
        let mut steps = vec![];
        let paired = self.profile.binding.is_some();
        if !paired {
            steps.push(say(
                "Pair WeChat in Conversations.",
                "在「会话」中绑定微信。",
            ));
        } else if health != Health::Online {
            steps.push(match health {
                Health::ReadingKeychain | Health::Keychain => say(
                    "Allow wx2gpt in the macOS Keychain prompt.",
                    "在 macOS 弹窗中允许 wx2gpt 读取钥匙串。",
                ),
                Health::Offline => say(
                    "Restore the network and wait for reconnection.",
                    "检查网络，等待微信重新连接。",
                ),
                Health::Revoked => say("Pair WeChat again.", "重新绑定微信。"),
                _ => say(
                    "Connect WeChat and wait until it is online.",
                    "连接微信，等到显示「已连接」。",
                ),
            });
        }
        if self.codex == Status::SignIn {
            steps.push(say(
                "Sign in to Codex on this Mac.",
                "请在这台 Mac 上登录 Codex。",
            ));
        } else if self.codex != Status::Ready {
            steps.push(tr(self.codex.guidance()))
        }
        if self.profile.dispatch_paused {
            steps.push(say("Resume forwarding in Settings.", "在设置中恢复转发。"))
        }
        if self.issues > 0 {
            steps.push(say(
                "Review account, folder and expiry in Conversations.",
                "在「会话」中核对账号、目录和授权期限。",
            ))
        }
        if !self.ac {
            steps.push(say(
                "Plug in your Mac and leave the lid open.",
                "接通电源，保持开盖。",
            ))
        }
        if !awake {
            steps.push(say(
                "Enable Keep Mac awake in Settings.",
                "在设置中开启接电时防休眠。",
            ))
        }
        let status = if !paired {
            tr("Not paired")
        } else {
            tr(health.label())
        };
        let counts = if self.profile.grants.is_empty() && self.profile.project_grants.is_empty() {
            say("No chats or projects shared", "尚未共享会话或项目").to_string()
        } else if self.issues == 0 {
            say("No issues found", "未发现异常").to_string()
        } else {
            format!("{} {}", self.issues, say("to review", "项待检查"))
        };
        let power = match (self.ac, awake) {
            (false, _) => say("AC power not detected", "未检测到外接电源"),
            (true, false) => say("Sleep possible", "可能休眠"),
            (true, true) => say("On AC · sleep prevention active", "已接电 · 防休眠运行中"),
        };
        let (tone, head) = if steps.is_empty() {
            (Tone::Ok, say("Local checks passed", "本机检查通过"))
        } else {
            (
                Tone::Warning,
                say("Check before leaving", "还有几项需要处理"),
            )
        };
        Sheet::new(tr("Before you leave"))
            .callout(tone, head, steps.join("\n"))
            .fact(tr("WeChat"), status)
            .fact("Codex", tr(self.codex.label()))
            .fact(say("Shared access", "会话授权"), counts)
            .fact(say("Power", "电源"), power)
            .note(say(
                "Leave the lid open. Lock the Mac and send “Reply OK” in WeChat to test a real reply.",
                "保持开盖。锁屏后在微信发「只回复 OK」，收到回答再出门。",
            ))
            .safe(say("Close", "关闭"))
            .primary(say("Copy diagnostics", "拷贝诊断摘要"), Intent::Confirm)
    }
}

#[test]
fn diagnostics_omit_user_supplied_fields() {
    let report = Report {
        profile: Profile {
            mac_label: Some("private-device-name".to_owned()),
            ..Profile::default()
        },
        codex: Status::Missing,
        ac: true,
        issues: 0,
    };
    let text = report.diagnostics(Health::Stopped, false);
    assert!(text.contains("Not paired"));
    assert!(text.contains("AC: true"));
    assert!(!text.contains("private-device-name"));
}
