//! Existing desktop conversations accept queued inputs only.

use std::thread;
use std::time::Instant;

use serde_json::json;

use crate::codex::{self, CallError, Connection, Correlation, CALL_TIMEOUT};
use crate::platform;

use crate::gateway::runtime::stopping;
use crate::gateway::timing::{Follow, Lost, Seen, Step};
use crate::gateway::{Gateway, RouteSlot, WorkGuard};

impl Gateway {
    /// Existing GUI conversation: verify, queue once, then correlate by clientId.
    pub(in crate::gateway) fn run_existing(
        &self,
        slot: &RouteSlot,
        text: &str,
        context: &str,
        work: &WorkGuard,
    ) -> String {
        let alias = &slot.config.alias;
        let Some(thread) = slot.config.thread_id.as_deref() else {
            return self
                .t(
                    "路由配置错误；未发送任何内容。",
                    "route configuration error; nothing was sent.",
                )
                .into();
        };
        let _busy = match self.claim_thread(thread) {
            Ok(guard) => guard,
            Err(msg) => return msg.into(),
        };
        let connection = match Connection::spawn(false) {
            Ok(c) => c,
            Err(_) => {
                return self
                    .t(
                        "Codex 不可用；未发送任何内容。",
                        "Codex is unavailable; nothing was sent.",
                    )
                    .into()
            }
        };
        self.track(&connection);
        match connection.call("thread/read", json!({ "threadId": thread }), CALL_TIMEOUT) {
            Ok(r) if codex::verify_existing(&r, thread, &slot.config.cwd) => {}
            _ => {
                return self
                    .t(
                        "会话校验失败；未发送任何内容。",
                        "conversation verification failed; nothing was sent.",
                    )
                    .into()
            }
        }
        match codex::thread_in_index(&connection, thread, &slot.config.cwd) {
            Ok(true) => {}
            Ok(false) => {
                return self
                    .t(
                        "会话不在本机未归档列表中；未发送任何内容。",
                        "conversation is not in the local non-archived index; nothing was sent.",
                    )
                    .into()
            }
            Err(_) => {
                return self
                    .t(
                        "本机列表检查失败；未发送任何内容。",
                        "local index check failed; nothing was sent.",
                    )
                    .into()
            }
        }
        self.submit_queued(
            &connection,
            thread,
            text,
            (&format!("[{alias}]"), slot.config.allow_text_reply),
            context,
            work,
        )
    }

    /// Queues `text` once into a verified conversation and waits for the turn
    /// carrying our client message ID. Never resubmits.
    pub(in crate::gateway) fn submit_queued(
        &self,
        connection: &Connection,
        thread: &str,
        text: &str,
        // Reply label and whether answer text may be sent back.
        (label, allow_text_reply): (&str, bool),
        context: &str,
        work: &WorkGuard,
    ) -> String {
        if stopping() {
            return self
                .t("已在提交前停止。", "stopped before submission.")
                .into();
        }
        let Ok(client_id) = platform::uuid_v4() else {
            return self
                .t(
                    "本机错误；未发送任何内容。",
                    "local error; nothing was sent.",
                )
                .into();
        };
        let params = json!({ "threadId": thread, "clientUserMessageId": client_id, "input": codex::input(text) });
        let queued = connection.call("thread/queue/add", params, CALL_TIMEOUT);
        if !matches!(queued, Err(CallError::Rpc)) {
            work.accept();
        }
        match queued {
            Ok(r) if codex::queue_ack(&r) => {}
            Err(CallError::Rpc) => {
                return self
                    .t(
                        "Codex 拒绝了请求；没有加入队列。",
                        "Codex rejected the request; nothing was queued.",
                    )
                    .into()
            }
            _ => {
                return self
                    .t(
                        "是否加入队列未知（无确认）。不会重试，请在 Codex 中查看。",
                        "queue status unknown (no acknowledgement). Not retried; check Codex.",
                    )
                    .into()
            }
        }
        println!("EXISTING_QUEUED");
        let mut queued = format!(
            "{label} {}",
            self.t(
                "已加入会话队列，正在等待结果。",
                "queued in the existing conversation; waiting for the result."
            )
        );
        if !allow_text_reply {
            queued.push('\n');
            queued.push_str(self.status_only_note());
        }
        self.say(context, &queued);
        // Follow by activity, not by a fixed deadline. Only positive evidence
        // for our own request keeps it alive: its turn running, or its
        // submission still listed in the queue. Other turns never count.
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        loop {
            thread::sleep(follow.interval(Instant::now()));
            if stopping() {
                return self.t("已停止跟踪。", "stopped following.").into();
            }
            let seen = match connection.call(
                "thread/turns/list",
                codex::turns_params(thread),
                CALL_TIMEOUT,
            ) {
                Ok(list) => match codex::correlate(&list, &client_id) {
                    Correlation::Pending => {
                        // Positive evidence only: our own turn running, or our
                        // submission still in the queue. Another turn being
                        // busy proves nothing about ours.
                        if codex::ours_in_progress(&list, &client_id)
                            || self.still_queued(connection, thread, &client_id)
                        {
                            Seen::Active
                        } else {
                            Seen::Quiet
                        }
                    }
                    Correlation::Completed(answer) => {
                        return self.completion_with(allow_text_reply, &answer)
                    }
                    Correlation::Failed => return self.t("任务失败。", "the turn failed.").into(),
                    Correlation::Ambiguous => {
                        return self
                            .t(
                                "无法安全对应结果，请在 Codex 中查看。",
                                "the result could not be correlated safely; check Codex.",
                            )
                            .into()
                    }
                },
                Err(CallError::Closed) => {
                    return self
                        .t(
                            "与 Codex 的连接已断开，无法继续跟踪，结果未知。不会重试，请在 Codex 中查看。",
                            "lost the connection to Codex; tracking stopped and the result is unknown. Not retried; check Codex.",
                        )
                        .into()
                }
                Err(_) => Seen::Error,
            };
            match follow.observe(Instant::now(), seen) {
                Step::Wait => {}
                Step::Notice => {
                    let minutes = follow.elapsed_minutes(Instant::now());
                    self.say(context, &self.still_working(label, minutes));
                }
                Step::Lost(why) => return self.lost_tracking(why),
            }
        }
    }

    /// Final message when following a request had to stop.
    pub(in crate::gateway) fn lost_tracking(&self, why: Lost) -> String {
        match why {
            Lost::NoActivity => self.t(
                "30 分钟内看不到该请求在运行或排队，已停止跟踪，结果未知。不会重试，请在 Codex 中查看。",
                "no visible progress or queue activity for 30 minutes; tracking stopped and the result is unknown. Not retried; check Codex.",
            ),
            Lost::ReadErrors => self.t(
                "多次无法读取会话状态，已停止跟踪，结果未知。不会重试，请在 Codex 中查看。",
                "the conversation state could not be read repeatedly; tracking stopped and the result is unknown. Not retried; check Codex.",
            ),
        }
        .into()
    }

    /// Whether our submission is listed in the conversation's queue. Reads
    /// at most 5 pages and only compares `clientUserMessageId`.
    fn still_queued(&self, connection: &Connection, thread: &str, client_id: &str) -> bool {
        let mut cursor = serde_json::Value::Null;
        for _ in 0..5 {
            let params = json!({ "threadId": thread, "limit": 10, "cursor": cursor });
            let Ok(page) = connection.call("thread/queue/list", params, CALL_TIMEOUT) else {
                return false;
            };
            if codex::queued(&page, client_id) == Some(true) {
                return true;
            }
            match page.get("nextCursor") {
                Some(serde_json::Value::String(c)) => cursor = json!(c),
                _ => return false,
            }
        }
        false
    }

    /// The turns of an existing (individually granted) conversation after a
    /// fresh check of the grant: thread/read and the local index.
    pub(in crate::gateway) fn verified_route_turns(
        &self,
        slot: &RouteSlot,
    ) -> Option<serde_json::Value> {
        let thread = slot.config.thread_id.as_deref()?;
        let connection = Connection::spawn(false).ok()?;
        self.track(&connection);
        match connection.call("thread/read", json!({ "threadId": thread }), CALL_TIMEOUT) {
            Ok(r) if codex::verify_existing(&r, thread, &slot.config.cwd) => {}
            _ => return None,
        }
        if !matches!(
            codex::thread_in_index(&connection, thread, &slot.config.cwd),
            Ok(true)
        ) {
            return None;
        }
        connection
            .call(
                "thread/turns/list",
                codex::turns_params(thread),
                CALL_TIMEOUT,
            )
            .ok()
    }
}
