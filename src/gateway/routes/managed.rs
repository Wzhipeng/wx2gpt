//! Isolated managed sessions and turn-scoped controls.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::codex::{self, CallError, Connection, ToolPolicy, TurnEnd, TurnTracker, CALL_TIMEOUT};
use crate::gateway::config::{self, RouteMode};
use crate::platform::{self, lock};

use super::existing::lost_tracking;
use crate::gateway::copy::{Message, NotSent, Outcome, Reply, StatusOnly, Unknown};
use crate::gateway::runtime::stopping;
use crate::gateway::tasks::{Control, State};
use crate::gateway::timing::{Follow, Seen, Step};
use crate::gateway::{ActiveTurn, Gateway, ManagedSession, RouteSlot, WorkGuard};

const EVENT_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, PartialEq, Eq)]
pub(in crate::gateway) enum ControlError {
    NotManaged,
    NoActiveTurn,
    WrongCode,
}

/// Controls apply only to the in-flight turn of a managed route with a matching code.
pub(in crate::gateway) fn check_control<'a>(
    mode: RouteMode,
    active: Option<&'a ActiveTurn>,
    code: &str,
) -> Result<&'a ActiveTurn, ControlError> {
    if mode != RouteMode::Managed {
        return Err(ControlError::NotManaged);
    }
    let active = active.ok_or(ControlError::NoActiveTurn)?;
    if platform::ct_eq(&active.code, &code.to_ascii_uppercase()) {
        Ok(active)
    } else {
        Err(ControlError::WrongCode)
    }
}

/// Small fixed cap on concurrent control (steer/stop) workers.
const MAX_CONTROL_WORKERS: usize = 4;
static CONTROL_WORKERS: AtomicUsize = AtomicUsize::new(0);

struct ControlPermit;

impl ControlPermit {
    fn acquire() -> Option<ControlPermit> {
        CONTROL_WORKERS
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                (n < MAX_CONTROL_WORKERS).then_some(n + 1)
            })
            .ok()
            .map(|_| ControlPermit)
    }
}

impl Drop for ControlPermit {
    fn drop(&mut self) {
        CONTROL_WORKERS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Gateway {
    /// Returns the live managed session, creating and verifying one if
    /// needed. `true` if an earlier session was lost and replaced.
    fn managed_session(&self, slot: &RouteSlot) -> Result<(ManagedSession, bool), NotSent> {
        let had_previous = {
            let runtime = lock(&slot.runtime);
            match &runtime.session {
                Some(s) if !s.connection.is_closed() => return Ok((s.clone(), false)),
                Some(_) => true,
                None => false,
            }
        };
        lock(&slot.runtime).session = None;
        let events = if self.approvals_for(slot) {
            codex::Events::ForwardHoldingApprovals
        } else {
            codex::Events::Forward
        };
        let connection = Connection::spawn_with(events).map_err(|_| NotSent::CodexUnavailable)?;
        self.track(&connection);
        self.write_gate(slot.config.grant())?;
        let cwd = &slot.config.cwd;
        // The text-only chat, or the default chat at its saved tool level.
        // The reply must echo the request; there is no fallback.
        let params = match slot.config.tools {
            Some(policy) => codex::tool_start_params(cwd, policy),
            None => codex::managed_start_params(cwd),
        };
        let r = connection
            .call("thread/start", params, CALL_TIMEOUT)
            .map_err(|_| NotSent::CreateFailed)?;
        let thread_id = match slot.config.tools {
            Some(policy) => codex::verify_tool_start(&r, cwd, policy).map(|s| s.thread_id),
            None => codex::verify_started(&r, cwd),
        }
        .ok_or(NotSent::VerifyFailed)?;
        let session = ManagedSession {
            connection,
            thread_id,
        };
        lock(&slot.runtime).session = Some(session.clone());
        println!("MANAGED_SESSION_STARTED");
        Ok((session, had_previous))
    }

    pub(in crate::gateway) fn run_managed(
        &self,
        slot: &RouteSlot,
        text: &str,
        context: &str,
        work: &WorkGuard,
    ) -> Outcome {
        let alias = &slot.config.alias;
        let label = work.label().to_owned();
        let Ok(code) = platform::turn_code() else {
            return Outcome::NotSent(NotSent::LocalError);
        };
        let session = match self.managed_session(slot) {
            Ok((session, replaced)) => {
                if replaced {
                    self.say(
                        context,
                        &Message::head(&label).line(self.t(
                            "上一段对话已结束，这条在新对话里处理。",
                            "The previous chat ended; this message starts a new one.",
                        )),
                    );
                }
                session
            }
            Err(why) => return Outcome::NotSent(why),
        };
        if let Err(why) = self.write_gate(slot.config.grant()) {
            return Outcome::NotSent(why);
        }
        let params = json!({ "threadId": session.thread_id, "input": codex::input(text) });
        let started = session.connection.call("turn/start", params, CALL_TIMEOUT);
        if !matches!(started, Err(CallError::Rpc)) {
            work.accept();
        }
        let turn_id = match started {
            Ok(r) => match codex::started_turn_id(&r) {
                Some(t) => t,
                None => {
                    self.discard_session(slot);
                    return Outcome::Unknown(Unknown::NoAck);
                }
            },
            Err(CallError::Rpc) => return Outcome::NotSent(NotSent::Rejected),
            Err(_) => {
                self.discard_session(slot);
                return Outcome::Unknown(Unknown::NoAck);
            }
        };
        lock(&slot.runtime).active = Some(ActiveTurn {
            turn_id: turn_id.clone(),
            code: code.clone(),
        });
        println!("MANAGED_TURN_STARTED");
        work.progress(State::Running);
        work.control(Some(Control {
            alias: self.control_handle(alias),
            code,
        }));
        let mut tracker = TurnTracker::new(&session.thread_id, &turn_id);
        // The session is our own child process: while it is alive and the
        // turn has not ended, the turn is known to be running. No deadline
        // closes it; it ends on a final event, /stop, a closed session or
        // worker shutdown.
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        let mut acknowledged = false;
        let mut told_approval = false;
        // Declined when dropped unanswered, on every way out of the loop.
        let mut held = None;
        loop {
            self.settle_approval(slot, &mut held);
            if stopping() {
                return Outcome::Unknown(Unknown::Stopping);
            }
            // A quick answer needs no extra bubble. A slow turn gets an
            // acknowledgement even if periodic updates were turned off.
            let now = Instant::now();
            let first = !acknowledged && follow.elapsed(now) >= Duration::from_secs(8);
            if held.is_some() {
                acknowledged = true;
            }
            match follow.observe(now, Seen::Active) {
                Step::Wait if !first || acknowledged => {}
                Step::Wait | Step::Notice => {
                    acknowledged = true;
                    if !session.connection.is_closed()
                        && self.write_gate(slot.config.grant()).is_ok()
                    {
                        let status = if held.is_some() {
                            self.t("等待你审批", "awaiting approval")
                        } else {
                            self.t("已开始，等待 Codex 回复", "waiting for Codex")
                        };
                        self.progress_update(context, &label, status, follow.elapsed_minutes(now));
                    }
                }
                Step::Lost(why) => {
                    self.discard_session(slot);
                    return lost_tracking(why);
                }
            }
            if let Some(ev) = session.connection.next_event(EVENT_WAIT) {
                if ev.get("method").and_then(|m| m.as_str())
                    == Some(codex::approvals::APPROVAL_REQUEST)
                {
                    self.ask_approval(
                        slot,
                        &session,
                        &turn_id,
                        &ev["params"],
                        &label,
                        context,
                        &mut held,
                    );
                    continue;
                }
                if ev.get("method").and_then(|m| m.as_str())
                    == Some(codex::approvals::REQUEST_RESOLVED)
                {
                    self.approval_resolved(&ev["params"], &mut held);
                    continue;
                }
                if ev.get("method").and_then(|m| m.as_str()) == Some(codex::APPROVAL_DECLINED) {
                    if !std::mem::replace(&mut told_approval, true) {
                        self.say(context, &self.approval_declined(&label));
                    }
                    continue;
                }
                tracker.observe(&ev);
                if let Some(end) = tracker.outcome() {
                    let reply = if slot.config.allow_text_reply {
                        Reply::Text
                    } else {
                        Reply::StatusOnly(StatusOnly::Chat)
                    };
                    return self.turn_outcome(end, reply);
                }
            }
            if session.connection.is_closed() {
                lock(&slot.runtime).session = None;
                return Outcome::Unknown(Unknown::Disconnected);
            }
        }
    }

    /// The name `/steer` and `/stop` use for a chat. The default chat has
    /// no alias to type, so it is 「默认」 / "Default", which no grant alias
    /// can be (aliases are lowercase ASCII).
    fn control_handle(&self, alias: &str) -> String {
        if self.default_alias.as_deref() == Some(alias) && !config::valid_alias(alias) {
            self.t("默认", "Default").to_owned()
        } else {
            alias.to_owned()
        }
    }

    /// The chat a typed `/steer` or `/stop` name means: the default
    /// chat's handle, or a typeable alias.
    fn control_slot(&self, typed: &str) -> Option<(String, Arc<RouteSlot>)> {
        let internal = self
            .default_alias
            .as_ref()
            .filter(|d| !config::valid_alias(d));
        if let Some(d) = internal.filter(|_| typed == "默认" || typed == "Default") {
            return self.slot(d).map(|s| (d.clone(), s));
        }
        self.typed_slot(typed).map(|s| (typed.to_owned(), s))
    }

    /// A managed chat's kind in a list: the text-only chat or the default
    /// chat at its level.
    pub(in crate::gateway) fn managed_kind(&self, tools: Option<ToolPolicy>) -> &'static str {
        match tools {
            None => self.t("只读对话", "read-only chat"),
            Some(ToolPolicy::Mac) => self.t("整台 Mac", "this Mac"),
            Some(ToolPolicy::Workspace) => self.t("工作区写入", "workspace writes"),
            Some(ToolPolicy::FollowCodex) => self.t("跟随 Codex", "follows Codex"),
        }
    }

    /// What a managed chat may do, in one sentence.
    pub(in crate::gateway) fn managed_note(&self, tools: Option<ToolPolicy>) -> &'static str {
        match tools {
            None => self.t("只读对话，不能用工具。", "Read-only chat without tools."),
            Some(ToolPolicy::Mac) => self.t(
                "默认聊天，可在这台 Mac 上运行命令、读写文件。",
                "Default chat; it can run commands and change files on this Mac.",
            ),
            Some(ToolPolicy::Workspace) => self.t(
                "默认聊天，可写入工作区和临时目录，可读取其他文件。",
                "Default chat; it writes in its workspace and temporary folders and can read other files.",
            ),
            Some(ToolPolicy::FollowCodex) if self.phone_approvals => self.t(
                "默认聊天，按 Mac 上的 Codex 设置运行；需要审批的命令会发到微信，由你单次同意或拒绝。",
                "Default chat; it follows the Mac's Codex settings. Commands that need approval come to WeChat for a one-time yes or no.",
            ),
            Some(ToolPolicy::FollowCodex) => self.t(
                "默认聊天，按 Mac 上的 Codex 设置运行，微信无法批准操作。",
                "Default chat; it follows the Mac's Codex settings and WeChat cannot approve steps.",
            ),
        }
    }

    /// Codex asked to approve a step; WeChat cannot approve, so it was
    /// declined and the task goes on without it.
    fn approval_declined(&self, label: &str) -> Message {
        Message::head(label).line(self.t(
            "有一步需要批准，微信无法批准，已拒绝。可在 Mac 上处理，或在设置里换一档权限。",
            "A step needed approval, which WeChat cannot give, so it was declined. Handle it on the Mac, or pick another level in Settings.",
        ))
    }

    /// How a followed turn ended.
    pub(in crate::gateway) fn turn_outcome(&self, end: TurnEnd, reply: Reply) -> Outcome {
        match end {
            TurnEnd::Completed(Some(answer)) => self.finished(reply, answer),
            TurnEnd::Completed(None) => Outcome::NoAnswer,
            TurnEnd::Ambiguous => Outcome::Ambiguous,
            TurnEnd::Interrupted => Outcome::Stopped,
            TurnEnd::Failed => Outcome::Failed,
        }
    }

    /// Closes a managed session whose state is untracked, so a later
    /// request can never merge into an unknown turn.
    fn discard_session(&self, slot: &RouteSlot) {
        let session = lock(&slot.runtime).session.take();
        if let Some(s) = session {
            s.connection.kill();
        }
    }

    /// `/steer` and `/stop` for the running turn of a managed route.
    pub(in crate::gateway) fn control(
        self: &Arc<Self>,
        alias: &str,
        code: &str,
        steer: Option<String>,
        context: String,
    ) {
        let Some((alias, slot)) = self.control_slot(alias) else {
            return self.say(&context, &self.unknown_alias());
        };
        let label = self.route_label(&alias);
        let refuse = |line: &str| {
            Message::status(self.lang, &label, self.t("没有发送", "not sent")).line(line)
        };
        let target = {
            let runtime = lock(&slot.runtime);
            match check_control(slot.config.mode, runtime.active.as_ref(), code) {
                Ok(active) => runtime
                    .session
                    .as_ref()
                    .map(|s| (s.clone(), active.turn_id.clone()))
                    .ok_or(self.t("没有进行中的任务。", "Nothing is running.")),
                Err(ControlError::NotManaged) => Err(self.t(
                    "只有默认聊天和安全聊天的任务可以调整或停止。",
                    "Only tasks of the default chat and the safe chat can be steered or stopped.",
                )),
                Err(ControlError::NoActiveTurn) => {
                    Err(self.t("没有进行中的任务。", "Nothing is running."))
                }
                Err(ControlError::WrongCode) => Err(self.t(
                    "代码和进行中的任务不一致。发「任务」看详情。",
                    "The code does not match the running task. Send tasks for details.",
                )),
            }
        };
        let (session, turn_id) = match target {
            Ok(t) => t,
            Err(line) => return self.say(&context, &refuse(line)),
        };
        // Steering writes to Codex; stopping a running task is always allowed.
        if steer.is_some() {
            if let Err(why) = self.write_gate(slot.config.grant()) {
                return self.say(&context, &refuse(why.line(self.lang)));
            }
        }
        let Some(worker) = ControlPermit::acquire() else {
            return self.say(&context, &refuse(NotSent::TooMany.line(self.lang)));
        };
        let gateway = self.clone();
        thread::spawn(move || {
            let _worker = worker;
            if stopping() {
                return;
            }
            let (state, line) = match steer {
                Some(text) => {
                    let params = json!({
                        "threadId": session.thread_id,
                        "expectedTurnId": turn_id,
                        "input": codex::input(&text)
                    });
                    match session.connection.call("turn/steer", params, CALL_TIMEOUT) {
                        Ok(r)
                            if r.get("turnId").and_then(|v| v.as_str())
                                == Some(turn_id.as_str()) =>
                        {
                            (
                                gateway.t("已调整", "steered"),
                                gateway
                                    .t("进行中的任务收到了补充。", "The running task received it."),
                            )
                        }
                        Err(CallError::Rpc) => (
                            gateway.t("没有发送", "not sent"),
                            gateway.t("任务可能已经结束。", "The task may have ended."),
                        ),
                        _ => (
                            gateway.t("结果未知", "result unknown"),
                            gateway.t("没有收到确认，不会重试。", "Not confirmed; not retried."),
                        ),
                    }
                }
                None => {
                    let params = json!({ "threadId": session.thread_id, "turnId": turn_id });
                    match session
                        .connection
                        .call("turn/interrupt", params, CALL_TIMEOUT)
                    {
                        Ok(_) => (
                            gateway.t("正在停止", "stopping"),
                            gateway.t("停下后会通知你。", "You will hear when it stops."),
                        ),
                        Err(CallError::Rpc) => (
                            gateway.t("没有停止", "not stopped"),
                            gateway.t("任务可能已经结束。", "The task may have ended."),
                        ),
                        Err(_) => (
                            gateway.t("结果未知", "result unknown"),
                            gateway.t("没有收到确认，不会重试。", "Not confirmed; not retried."),
                        ),
                    }
                }
            };
            let label = gateway.route_label(&slot.config.alias);
            gateway.say(
                &context,
                &Message::status(gateway.lang, &label, state).line(line),
            );
        });
    }
}
