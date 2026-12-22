//! "检查" and "暂停" from the phone. The check covers this Mac only: the
//! WeChat connection as seen by the poller, whether Codex starts, and which
//! optional services are on. Pausing stops all forwarding until the Mac
//! resumes it; running tasks continue and still report.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use crate::codex::Connection;
use crate::platform::{self, lock};

use super::copy::{Message, PhoneLanguage};
use super::Gateway;

/// The poller saw WeChat this recently.
const RECENT_POLL_MS: u64 = 2 * 60 * 1000;

impl Gateway {
    /// Runs in the background: starting Codex can take a moment.
    pub(super) fn health_check(self: &Arc<Self>, context: String) {
        if self.health_busy.swap(true, Ordering::SeqCst) {
            return self.say(
                &context,
                &Message::head(self.t("正在检查，请稍候。", "Check in progress.")),
            );
        }
        let gateway = self.clone();
        thread::spawn(move || {
            let text = gateway.health_text(Connection::spawn(false).map(|c| c.kill()).is_ok());
            gateway.health_busy.store(false, Ordering::SeqCst);
            let _ = gateway.reply(&context, &text);
        });
    }

    fn health_text(&self, codex_ok: bool) -> String {
        let gap = self.lang.state_gap();
        let row = |name: &str, state: &str| format!("{name}{gap}{state}");
        let wechat = match self.intake.last_ok_ms() {
            Some(ms) if platform::now_ms().saturating_sub(ms) <= RECENT_POLL_MS => {
                self.t("正常", "connected")
            }
            _ => self.t("最近没有收到更新", "no recent updates"),
        };
        let codex = if codex_ok {
            self.t("可以启动", "starts")
        } else {
            self.t("启动失败", "does not start")
        };
        let mut rows = vec![row(self.t("微信", "WeChat"), wechat), row("Codex", codex)];
        if self.dot.is_some() || self.events.is_some() {
            let dot = match &self.events {
                Some(e) if !e.connected() => self.t("没连上", "not connected"),
                _ => self.t("已连上", "connected"),
            };
            rows.push(row("Dot", dot));
        }
        let notify = match &self.notify {
            Some(gate) if gate.allowed() => self.t("已开启", "on"),
            _ => self.t("没开启", "off"),
        };
        rows.push(row(self.t("通知", "Notifications"), notify));
        rows.push(row(
            self.t("转发", "Forwarding"),
            if self.dispatch_paused() {
                self.t("已暂停，请在 Mac 上恢复", "paused; resume on the Mac")
            } else {
                self.t("正常", "on")
            },
        ));
        if self.access.pending_review() {
            rows.push(self.review_hint().to_owned());
        }
        let head = match &self.mac_label {
            Some(label) => format!("{} · {label}", self.t("检查", "Check")),
            None => self.t("检查", "Check").to_owned(),
        };
        Message::head(head)
            .line(format!("wx2gpt {}", env!("CARGO_PKG_VERSION")))
            .section(rows.join("\n"))
            .section(self.t(
                "只检查这台 Mac，不代表云端服务正常。",
                "This checks this Mac only, not any cloud service.",
            ))
            .render()
    }

    /// "暂停": no request goes anywhere until the Mac resumes forwarding.
    /// The pause holds in memory at once and is saved before the phone is
    /// told. If saving fails it still holds, this run ends without an
    /// automatic restart, and both the phone and the Mac say so.
    pub(super) fn pause_dispatch(&self, context: &str) {
        self.cancel_actions();
        lock(&self.phone).clear_pending();
        if !self.dispatch_paused.swap(true, Ordering::SeqCst) {
            println!("PHONE paused");
        }
        if self.access.pause().is_err() {
            self.pause_unsaved.store(true, Ordering::SeqCst);
            self.say(
                context,
                &Message::head(self.t("已暂停，但没能保存", "Paused, but not saved"))
                    .line(self.t(
                        "wx2gpt 已停止连接，不会自动重连。",
                        "wx2gpt has disconnected and will not reconnect by itself.",
                    ))
                    .next(self.t(
                        "请在 Mac 上查看 wx2gpt 的提示。",
                        "Check the notice in wx2gpt on the Mac.",
                    )),
            );
            return;
        }
        self.say(
            context,
            &Message::head(self.t("已暂停全部转发", "All forwarding paused"))
                .line(self.t(
                    "进行中的任务会继续，但结果只回传状态，恢复后也不会补发。",
                    "Running tasks continue, but only their status comes back; answers are not resent after resuming.",
                ))
                .next(match self.lang {
                    PhoneLanguage::Chinese => "要恢复，请在 Mac 上点「恢复转发」。".to_owned(),
                    PhoneLanguage::English => {
                        "To resume, click \"Resume forwarding\" on the Mac.".to_owned()
                    }
                }),
        );
    }

    /// The Mac resumed forwarding. Only honoured once the saved settings no
    /// longer hold a pause, so a stale or early request changes nothing, and
    /// never after a pause that could not be saved.
    pub(super) fn resume_dispatch(&self) {
        if self.pause_unsaved() || self.access.paused() {
            return;
        }
        if self.dispatch_paused.swap(false, Ordering::SeqCst) {
            println!("PHONE active");
        }
    }
}
