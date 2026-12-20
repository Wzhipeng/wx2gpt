//! Isolated managed sessions and turn-scoped controls.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::codex::{self, CallError, Connection, TurnEnd, TurnTracker, CALL_TIMEOUT};
use crate::gateway::config::RouteMode;
use crate::platform::{self, lock};

use crate::gateway::runtime::stopping;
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
    /// Returns the live managed session, creating and verifying one if needed.
    fn managed_session(
        &self,
        slot: &RouteSlot,
    ) -> Result<(ManagedSession, &'static str), &'static str> {
        let had_previous = {
            let runtime = lock(&slot.runtime);
            match &runtime.session {
                Some(s) if !s.connection.is_closed() => return Ok((s.clone(), "")),
                Some(_) => true,
                None => false,
            }
        };
        lock(&slot.runtime).session = None;
        let connection = Connection::spawn(true).map_err(|_| {
            self.t(
                "Codex 不可用；没有开始。",
                "Codex is unavailable; nothing was started.",
            )
        })?;
        self.track(&connection);
        let r = connection
            .call(
                "thread/start",
                codex::managed_start_params(&slot.config.cwd),
                CALL_TIMEOUT,
            )
            .map_err(|_| {
                self.t(
                    "无法启动只读会话；未发送任何内容。",
                    "managed session could not be started; nothing was sent.",
                )
            })?;
        let thread_id = codex::verify_started(&r, &slot.config.cwd).ok_or(self.t(
            "只读会话未通过校验；未发送任何内容。",
            "managed session failed verification; nothing was sent.",
        ))?;
        let session = ManagedSession {
            connection,
            thread_id,
        };
        lock(&slot.runtime).session = Some(session.clone());
        println!("MANAGED_SESSION_STARTED");
        let note = if had_previous {
            self.t(
                "上一个会话已结束，已开始新会话。",
                "previous managed session ended; new session. ",
            )
        } else {
            self.t("已开始新会话。", "new managed session. ")
        };
        Ok((session, note))
    }

    pub(in crate::gateway) fn run_managed(
        &self,
        slot: &RouteSlot,
        text: &str,
        context: &str,
        work: &WorkGuard,
    ) -> String {
        let alias = &slot.config.alias;
        let Ok(code) = platform::turn_code() else {
            return self
                .t(
                    "本机错误；未发送任何内容。",
                    "local error; nothing was sent.",
                )
                .into();
        };
        let (session, note) = match self.managed_session(slot) {
            Ok(s) => s,
            Err(msg) => return msg.into(),
        };
        if stopping() {
            return self
                .t("已在提交前停止。", "stopped before submission.")
                .into();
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
                    return self.t("未确认任务已开始；已关闭该会话，不会重试。", "turn start was not confirmed; the managed session was closed. Not retried.").into();
                }
            },
            Err(CallError::Rpc) => {
                return self
                    .t("Codex 拒绝了这次任务。", "Codex rejected the turn.")
                    .into()
            }
            Err(_) => {
                self.discard_session(slot);
                return self
                    .t(
                        "任务是否开始未知；已关闭该会话，不会重试。",
                        "turn start status unknown; the managed session was closed. Not retried.",
                    )
                    .into();
            }
        };
        lock(&slot.runtime).active = Some(ActiveTurn {
            turn_id: turn_id.clone(),
            code: code.clone(),
        });
        println!("MANAGED_TURN_STARTED");
        let started = match self.lang {
            crate::gateway::PhoneLanguage::Chinese => format!("[{alias}] {note}已开始处理，代码 {code}。可发送 /steer {alias} {code} 内容 调整，或 /stop {alias} {code} 停止。"),
            crate::gateway::PhoneLanguage::English => format!("[{alias}] {note}Turn started, code {code}. Use /steer {alias} {code} TEXT or /stop {alias} {code}."),
        };
        self.say(context, &started);
        let mut tracker = TurnTracker::new(&session.thread_id, &turn_id);
        // The session is our own child process: while it is alive and the
        // turn has not ended, the turn is known to be running. No deadline
        // closes it; it ends on a final event, /stop, a closed session or
        // worker shutdown.
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        loop {
            if stopping() {
                return self.t("已停止跟踪。", "stopped following.").into();
            }
            match follow.observe(Instant::now(), Seen::Active) {
                Step::Wait => {}
                Step::Notice => {
                    let minutes = follow.elapsed_minutes(Instant::now());
                    self.say(context, &self.still_working(&format!("[{alias}]"), minutes));
                }
                Step::Lost(why) => {
                    self.discard_session(slot);
                    return self.lost_tracking(why);
                }
            }
            if let Some(ev) = session.connection.next_event(EVENT_WAIT) {
                tracker.observe(&ev);
                match tracker.outcome() {
                    None => continue,
                    Some(TurnEnd::Completed(Some(answer))) => {
                        return self.completion(slot, &answer)
                    }
                    Some(TurnEnd::Completed(None)) => {
                        return self
                            .t(
                                "已完成，但没有最终回答。",
                                "completed, but no final answer was reported.",
                            )
                            .into()
                    }
                    Some(TurnEnd::Ambiguous) => {
                        return self
                            .t(
                                "已完成，但最终回答不唯一。",
                                "completed with an ambiguous final answer.",
                            )
                            .into()
                    }
                    Some(TurnEnd::Interrupted) => return self.t("已停止。", "stopped.").into(),
                    Some(TurnEnd::Failed) => {
                        return self.t("任务失败。", "the turn failed.").into()
                    }
                }
            }
            if session.connection.is_closed() {
                lock(&slot.runtime).session = None;
                return self
                    .t(
                        "Codex 会话已关闭，无法继续跟踪，结果未知。不会重试。",
                        "the Codex session closed; tracking stopped and the result is unknown. Not retried.",
                    )
                    .into();
            }
        }
    }

    /// Closes a managed session whose state is untracked, so a later /ask can
    /// never merge into an unknown turn. The next /ask starts a fresh session.
    fn discard_session(&self, slot: &RouteSlot) {
        let session = lock(&slot.runtime).session.take();
        if let Some(s) = session {
            s.connection.kill();
        }
    }

    pub(in crate::gateway) fn control(
        self: &Arc<Self>,
        alias: &str,
        code: &str,
        steer: Option<String>,
        context: String,
    ) {
        let Some(slot) = self.slot(alias) else {
            self.say(&context, "Unknown alias. Send /routes.");
            return;
        };
        let target = {
            let runtime = lock(&slot.runtime);
            match check_control(slot.config.mode, runtime.active.as_ref(), code) {
                Ok(active) => match &runtime.session {
                    Some(s) => Ok((s.clone(), active.turn_id.clone())),
                    None => Err("no live managed session."),
                },
                Err(ControlError::NotManaged) => Err("controls only apply to managed routes."),
                Err(ControlError::NoActiveTurn) => Err("no running turn."),
                Err(ControlError::WrongCode) => Err("turn code does not match the running turn."),
            }
        };
        let (session, turn_id) = match target {
            Ok(t) => t,
            Err(msg) => {
                self.say(&context, &format!("[{alias}] {msg}"));
                return;
            }
        };
        let Some(worker) = ControlPermit::acquire() else {
            self.say(
                &context,
                &format!("[{alias}] too many control requests in flight; try again shortly."),
            );
            return;
        };
        let gateway = self.clone();
        let alias = alias.to_owned();
        thread::spawn(move || {
            let _worker = worker;
            if stopping() {
                return;
            }
            let msg = match steer {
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
                            "steer accepted by the running turn."
                        }
                        Err(CallError::Rpc) => "steer rejected (the turn may have ended).",
                        _ => "steer status unknown. Not retried.",
                    }
                }
                None => {
                    let params = json!({ "threadId": session.thread_id, "turnId": turn_id });
                    match session
                        .connection
                        .call("turn/interrupt", params, CALL_TIMEOUT)
                    {
                        Ok(_) => "stop requested; waiting for the turn to end.",
                        Err(CallError::Rpc) => "stop rejected (the turn may have ended).",
                        Err(_) => "stop status unknown. Not retried.",
                    }
                }
            };
            gateway.say(&context, &format!("[{alias}] {msg}"));
        });
    }
}
