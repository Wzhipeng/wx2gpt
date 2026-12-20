//! Existing desktop conversations accept queued inputs only.

use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::codex::{self, CallError, Connection, Correlation, CALL_TIMEOUT};
use crate::platform;

use super::runtime::stopping;
use super::{Gateway, RouteSlot};

const EXISTING_WAIT: Duration = Duration::from_secs(10 * 60);
const EXISTING_POLL: Duration = Duration::from_secs(3);

impl Gateway {
    /// Existing GUI conversation: verify, queue once, then correlate by clientId.
    pub(super) fn run_existing(&self, slot: &RouteSlot, text: &str, context: &str) -> String {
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
            &format!("[{alias}]"),
            slot.config.allow_text_reply,
            context,
        )
    }

    /// Queues `text` once into a verified conversation and waits for the turn
    /// carrying our client message ID. Never resubmits.
    pub(super) fn submit_queued(
        &self,
        connection: &Connection,
        thread: &str,
        text: &str,
        label: &str,
        allow_text_reply: bool,
        context: &str,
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
        match connection.call("thread/queue/add", params, CALL_TIMEOUT) {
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
        let deadline = Instant::now() + EXISTING_WAIT;
        while Instant::now() < deadline {
            thread::sleep(EXISTING_POLL);
            match connection.call(
                "thread/turns/list",
                codex::turns_params(thread),
                CALL_TIMEOUT,
            ) {
                Ok(list) => match codex::correlate(&list, &client_id) {
                    Correlation::Pending => {}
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
                            "Codex 连接已关闭，结果未知。不会重试。",
                            "Codex connection closed; result unknown. Not retried.",
                        )
                        .into()
                }
                Err(_) => {}
            }
        }
        self.t(
            "10 分钟后仍未完成或结果未知。不会重试，请在 Codex 中查看。",
            "still pending or unknown after 10 minutes. Not retried; check Codex.",
        )
        .into()
    }
}
