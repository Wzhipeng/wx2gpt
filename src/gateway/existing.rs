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
            return "route configuration error; nothing was sent.".into();
        };
        let connection = match Connection::spawn(false) {
            Ok(c) => c,
            Err(_) => return "Codex is unavailable; nothing was sent.".into(),
        };
        self.track(&connection);
        match connection.call("thread/read", json!({ "threadId": thread }), CALL_TIMEOUT) {
            Ok(r) if codex::verify_existing(&r, thread, &slot.config.cwd) => {}
            _ => return "conversation verification failed; nothing was sent.".into(),
        }
        match codex::thread_in_index(&connection, thread, &slot.config.cwd) {
            Ok(true) => {}
            Ok(false) => {
                return "conversation is not in the local non-archived index; nothing was sent."
                    .into()
            }
            Err(_) => return "local index check failed; nothing was sent.".into(),
        }
        if stopping() {
            return "stopped before submission.".into();
        }
        let Ok(client_id) = platform::uuid_v4() else {
            return "local error; nothing was sent.".into();
        };
        let params = json!({ "threadId": thread, "clientUserMessageId": client_id, "input": codex::input(text) });
        match connection.call("thread/queue/add", params, CALL_TIMEOUT) {
            Ok(r) if codex::queue_ack(&r) => {}
            Err(CallError::Rpc) => return "Codex rejected the request; nothing was queued.".into(),
            _ => {
                return "queue status unknown (no acknowledgement). Not retried; check Codex."
                    .into()
            }
        }
        println!("EXISTING_QUEUED");
        self.say(
            context,
            &format!("[{alias}] queued in the existing conversation; waiting for the result."),
        );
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
                    Correlation::Completed(answer) => return self.completion(slot, &answer),
                    Correlation::Failed => return "the turn failed.".into(),
                    Correlation::Ambiguous => {
                        return "the result could not be correlated safely; check Codex.".into()
                    }
                },
                Err(CallError::Closed) => {
                    return "Codex connection closed; result unknown. Not retried.".into()
                }
                Err(_) => {}
            }
        }
        "still pending or unknown after 10 minutes. Not retried; check Codex.".into()
    }
}
