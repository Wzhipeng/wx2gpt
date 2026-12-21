//! Command approvals answered from the phone: the default chat in Follow
//! Codex, opted in on the Mac.
//!
//! A command approval of the running managed turn is checked
//! ([`codex::approvals`]), then shown on the phone with a fresh one-time
//! code. Only a later message (`同意 CODE` / `拒绝 CODE`, `approve CODE` /
//! `deny CODE`), sent after the prompt was confirmed delivered and before
//! its deadline, answers it, and only with a one-time accept or a refusal.
//! Anything else declines it: another request while one waits, an
//! unclear command, a prompt WeChat did not confirm, the deadline, a
//! pause, changed access, a closed session, the end of the turn or the
//! worker stopping. The managed loop never waits on the phone; it looks at
//! the answer between events.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::codex::approvals::{self, CommandApproval, Unusable};
use crate::codex::{Connection, ToolPolicy};
use crate::platform::{self, lock};

use super::copy::{Message, PhoneLanguage};
use super::intake::{Arrival, Boundary};
use super::runtime::stopping;
use super::{Gateway, ManagedSession, RouteSlot};

/// How long a prompt can be answered.
pub(super) const APPROVAL_WINDOW: Duration = Duration::from_secs(5 * 60);
/// Wrong codes before the request is refused.
const MAX_WRONG: u8 = 3;

/// The approval waiting on the phone.
pub(super) struct Pending {
    code: String,
    boundary: Boundary,
    deadline: Instant,
    answer: Option<bool>,
    wrong: u8,
}

/// A held request of the running turn. Declined if dropped unanswered,
/// whatever ends the turn.
pub(super) struct Held<'a> {
    gateway: &'a Gateway,
    connection: Arc<Connection>,
    request: CommandApproval,
    label: String,
    context: String,
    answered: bool,
}

impl Held<'_> {
    /// Answers Codex once and says what happened.
    fn finish(mut self, accept: bool, line: &str) {
        self.answered = true;
        let result = if accept {
            self.request.accept()
        } else {
            self.request.refuse()
        };
        let sent = self
            .connection
            .answer(&self.request.request_id, result)
            .is_ok();
        let g = self.gateway;
        let line = if sent {
            line
        } else {
            g.t(
                "答复没有送达 Codex，命令不会因此运行。",
                "The answer did not reach Codex, so the command will not run because of it.",
            )
        };
        g.say(&self.context, &Message::head(&self.label).line(line));
    }
}

impl Held<'_> {
    /// Codex settled the request itself; no answer can be given now.
    fn settled_elsewhere(mut self) {
        self.answered = true;
        let g = self.gateway;
        g.say(
            &self.context,
            &Message::head(&self.label).line(g.t(
                "这个审批已由 Codex 结束（在别处处理或任务已结束），微信的答复不再生效。",
                "Codex settled this approval itself (handled elsewhere or the task ended); a reply from WeChat no longer applies.",
            )),
        );
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        *lock(&self.gateway.approval) = None;
        if self.answered {
            return;
        }
        let _ = self
            .connection
            .answer(&self.request.request_id, self.request.refuse());
        let g = self.gateway;
        g.say(
            &self.context,
            &Message::head(&self.label).line(g.t(
                "审批已取消：任务结束或中断，命令没有运行。",
                "Approval cancelled: the task ended or was interrupted; the command did not run.",
            )),
        );
    }
}

impl Gateway {
    /// Whether `slot`'s session may hold approvals for the phone.
    pub(super) fn approvals_for(&self, slot: &RouteSlot) -> bool {
        self.phone_approvals
            && slot.config.tools == Some(ToolPolicy::FollowCodex)
            && self.default_alias.as_deref() == Some(slot.config.alias.as_str())
    }

    /// Still allowed right now: running, same saved access, not paused,
    /// and the default chat's grant as saved.
    fn approvals_still_allowed(&self, slot: &RouteSlot) -> bool {
        !stopping()
            && self.approvals_for(slot)
            && self.access_current()
            && !self.dispatch_paused()
            && !self.access.paused()
            && self.access.granted(slot.config.grant())
    }

    /// A forwarded approval request of the running turn: asked on the
    /// phone, or declined at once with the reason.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ask_approval<'a>(
        &'a self,
        slot: &RouteSlot,
        session: &ManagedSession,
        turn_id: &str,
        params: &Value,
        label: &str,
        context: &str,
        held: &mut Option<Held<'a>>,
    ) {
        let decline = |line: &str| {
            if let Some(id) = params.get("requestId") {
                let _ = match approvals::refusal(params) {
                    Some(result) => session.connection.answer(id, result),
                    None => session.connection.refuse(id),
                };
            }
            self.say(
                context,
                &Message::head(label).line(line).line(self.t(
                    "命令没有运行。可在 Mac 上处理。",
                    "The command did not run. You can handle it on the Mac.",
                )),
            );
        };
        if held.is_some() {
            return decline(self.t(
                "已有一个审批在等待，新的请求已拒绝。",
                "Another approval is waiting, so this request was declined.",
            ));
        }
        let request = match approvals::command_approval(
            params,
            &session.thread_id,
            turn_id,
            &slot.config.cwd,
        ) {
            Ok(request) => request,
            Err(why) => return decline(self.unusable_line(why)),
        };
        if !self.approvals_still_allowed(slot) {
            return decline(self.t(
                "转发已暂停或权限已变化，审批请求已拒绝。",
                "Forwarding is paused or access changed, so the request was declined.",
            ));
        }
        let Ok(code) = platform::approval_code() else {
            return decline(self.t("无法生成代码。", "Could not make a code."));
        };
        let prompt = self.approval_prompt(label, &request.command, &code);
        let Some(boundary) = self.reply_exact_marked(context, &prompt.render()) else {
            return decline(self.t(
                "审批请求没有确认送达微信，已拒绝。",
                "WeChat did not confirm the approval request, so it was declined.",
            ));
        };
        *lock(&self.approval) = Some(Pending {
            code,
            boundary,
            deadline: Instant::now() + APPROVAL_WINDOW,
            answer: None,
            wrong: 0,
        });
        *held = Some(Held {
            gateway: self,
            connection: session.connection.clone(),
            request,
            label: label.to_owned(),
            context: context.to_owned(),
            answered: false,
        });
    }

    /// `serverRequest/resolved` for the held request: it is over at once.
    pub(super) fn approval_resolved(&self, params: &Value, held: &mut Option<Held<'_>>) {
        let same = held
            .as_ref()
            .is_some_and(|h| params.get("requestId") == Some(&h.request.request_id));
        if same {
            if let Some(h) = held.take() {
                h.settled_elsewhere();
            }
        }
    }

    /// Between events: answers a held request once the phone answered, or
    /// declines it when it can no longer be answered.
    pub(super) fn settle_approval(&self, slot: &RouteSlot, held: &mut Option<Held<'_>>) {
        let Some(h) = held.as_ref() else {
            return;
        };
        let (answer, expired) = match lock(&self.approval).as_ref() {
            Some(p) => (p.answer, Instant::now() >= p.deadline),
            None => (None, true),
        };
        let line = if h.connection.is_closed() || !self.approvals_still_allowed(slot) {
            Some((
                false,
                self.t(
                    "转发已暂停、权限已变化或连接已断开，审批已拒绝，命令没有运行。",
                    "Forwarding paused, access changed or the session closed, so the approval was declined; the command did not run.",
                ),
            ))
        } else {
            match answer {
                Some(true) => Some((
                    true,
                    self.t(
                        "已同意，这条命令只运行这一次。",
                        "Approved. The command runs this once only.",
                    ),
                )),
                Some(false) => Some((
                    false,
                    self.t(
                        "已拒绝，命令没有运行。",
                        "Declined. The command did not run.",
                    ),
                )),
                None if expired => Some((
                    false,
                    self.t(
                        "审批已超时，已拒绝，命令没有运行。",
                        "The approval timed out and was declined; the command did not run.",
                    ),
                )),
                None => None,
            }
        };
        if let Some((accept, line)) = line {
            if let Some(h) = held.take() {
                h.finish(accept, line);
            }
        }
    }

    /// `同意 CODE` / `拒绝 CODE` from the phone. `code` is `None` for the
    /// bare word, which is ordinary text unless an approval is waiting.
    /// Returns `false` if the message is ordinary text after all.
    pub(super) fn answer_approval(
        &self,
        approve: bool,
        code: Option<&str>,
        context: &str,
        a: Arrival,
    ) -> bool {
        let mut pending = lock(&self.approval);
        let line = match (pending.as_mut(), code) {
            (None, None) => return false,
            // A code is never ordinary chat, even with approvals off.
            (None, Some(_)) => self.t(
                "现在没有等待中的审批，没有转发。",
                "No approval is waiting; nothing was forwarded.",
            ),
            (Some(_), None) => self.t(
                "有审批在等待：请回复「同意 代码」或「拒绝 代码」，代码见审批消息。",
                "An approval is waiting: reply approve CODE or deny CODE, with the code from that message.",
            ),
            (Some(p), Some(code)) => {
                if p.answer.is_some() {
                    self.t("这个审批已收到答复。", "That approval was already answered.")
                } else if !p.boundary.admits(a) {
                    self.t(
                        "这条早于审批消息送达，请重新发送。",
                        "This was sent before the approval message arrived; send it again.",
                    )
                } else if Instant::now() >= p.deadline {
                    self.t(
                        "审批已超时，会被拒绝。",
                        "The approval timed out and will be declined.",
                    )
                } else if platform::ct_eq(&code.to_ascii_uppercase(), &p.code) {
                    p.answer = Some(approve);
                    // The managed loop answers Codex and confirms.
                    return true;
                } else {
                    p.wrong += 1;
                    if p.wrong >= MAX_WRONG {
                        p.answer = Some(false);
                        self.t(
                            "代码错误次数过多，审批已拒绝。",
                            "Too many wrong codes; the approval is declined.",
                        )
                    } else {
                        self.t(
                            "代码不对，没有答复，也没有转发。",
                            "Wrong code; nothing was answered or forwarded.",
                        )
                    }
                }
            }
        };
        drop(pending);
        self.say(context, &self.not_sent(line));
        true
    }

    /// "默认聊天 · 需要批准 / 命令 / 回复「同意 K7Q2MX」…"
    fn approval_prompt(&self, label: &str, command: &str, code: &str) -> Message {
        let minutes = APPROVAL_WINDOW.as_secs() / 60;
        Message::head(format!("{label} · {}", self.t("需要批准", "approval needed")))
            .line(self.t(
                "Codex 想运行这条命令：",
                "Codex wants to run this command:",
            ))
            .line(command)
            .line(self.t(
                "在默认聊天的工作目录中运行（不显示路径），不授予网络或其他权限。",
                "Runs in the default chat's working folder (path not shown), with no network or other permission added.",
            ))
            .next(match self.lang {
                PhoneLanguage::Chinese => format!(
                    "回复「同意 {code}」只运行这一次，或「拒绝 {code}」。{minutes} 分钟内有效，超时自动拒绝。"
                ),
                PhoneLanguage::English => format!(
                    "Reply approve {code} to run it this once, or deny {code}. Valid for {minutes} minutes; then it is declined."
                ),
            })
    }

    fn unusable_line(&self, why: Unusable) -> &'static str {
        match why {
            Unusable::OtherContext => self.t(
                "这个请求不在默认聊天的工作目录或本机运行，已拒绝。",
                "This request is not for this Mac in the default chat's folder, so it was declined.",
            ),
            Unusable::MorePermissions => self.t(
                "这个请求还要网络或其他权限，微信只批准单次运行命令，已拒绝。",
                "This request also asks for network or other permissions; WeChat approves single command runs only, so it was declined.",
            ),
            Unusable::OtherTurn | Unusable::Malformed => self.t(
                "收到一个无法确认的审批请求，已拒绝。",
                "An approval request could not be verified, so it was declined.",
            ),
            Unusable::NoOneTimeAccept => self.t(
                "这个请求只能长期授权，微信只批准单次运行，已拒绝。",
                "This request only allows lasting permission; WeChat approves single runs only, so it was declined.",
            ),
            Unusable::TooLong => self.t(
                "命令太长，无法完整显示，已拒绝。",
                "The command is too long to show in full, so it was declined.",
            ),
            Unusable::Unprintable => self.t(
                "命令含有无法显示的字符，已拒绝。",
                "The command has characters that cannot be shown, so it was declined.",
            ),
            Unusable::Sensitive => self.t(
                "命令可能含有凭据或个人路径，不发到微信，已拒绝。",
                "The command may contain a credential or a personal path, so it was not sent to WeChat and was declined.",
            ),
        }
    }

    /// Sends text exactly as given, marked like [`Gateway::send_marked`].
    /// Only for an approval prompt whose command passed
    /// [`approvals::command_approval`]'s checks, so it must not be masked
    /// (a masked command would not be the one that runs).
    fn reply_exact_marked(&self, context: &str, text: &str) -> Option<Boundary> {
        if stopping() || !self.access_current() {
            return None;
        }
        let sent_ms = platform::now_ms();
        let delivered = self.outbox.send(context, text);
        println!("REPLY_{}", delivered.label().to_ascii_uppercase());
        (delivered == crate::wechat::Delivery::Confirmed).then(|| self.intake.after(sent_ms))
    }
}
