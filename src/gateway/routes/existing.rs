//! Existing desktop conversations accept queued inputs only.

use std::thread;
use std::time::Instant;

use serde_json::json;

use crate::codex::projects::read_account_tag;
use crate::codex::{self, CallError, Connection, Correlation, CALL_TIMEOUT};
use crate::gateway::config::Route;
use crate::platform;

use crate::gateway::copy::{NotSent, Outcome, Reply, StatusOnly, Unknown};
use crate::gateway::runtime::stopping;
use crate::gateway::tasks::State;
use crate::gateway::timing::{Follow, Lost, Seen, Step};
use crate::gateway::{Gateway, GrantRef, RouteSlot, WorkGuard};

/// Who a queued request is for, as shown on the phone.
pub(in crate::gateway) struct Queued<'a> {
    pub label: &'a str,
    /// The grant to recheck right before queueing.
    pub grant: GrantRef<'a>,
    /// The last Codex-side check (account, project), run right before the
    /// saved settings are checked and the request is queued, and again
    /// before a late answer is shown.
    pub recheck: &'a dyn Fn(&Connection) -> Result<(), NotSent>,
    /// Whose setting keeps the answer off the phone, if any: the effective
    /// policy, possibly narrower than the grant's.
    pub status_only: Option<StatusOnly>,
    pub context: &'a str,
}

impl Gateway {
    /// Existing GUI conversation: verify, queue once, then correlate by clientId.
    pub(in crate::gateway) fn run_existing(
        &self,
        slot: &RouteSlot,
        text: &str,
        context: &str,
        work: &WorkGuard,
    ) -> Outcome {
        let Some(thread) = slot.config.thread_id.as_deref() else {
            return Outcome::NotSent(NotSent::LocalError);
        };
        let _busy = match self.claim_thread(thread) {
            Ok(guard) => guard,
            Err(why) => return Outcome::NotSent(why),
        };
        let Ok(connection) = Connection::spawn(false) else {
            return Outcome::NotSent(NotSent::CodexUnavailable);
        };
        self.track(&connection);
        match connection.call("thread/read", json!({ "threadId": thread }), CALL_TIMEOUT) {
            Ok(r) if codex::verify_existing(&r, thread, &slot.config.cwd) => {}
            _ => return Outcome::NotSent(NotSent::VerifyFailed),
        }
        match codex::thread_in_index(&connection, thread, &slot.config.cwd) {
            Ok(true) => {}
            Ok(false) => return Outcome::NotSent(NotSent::NotListed),
            Err(_) => return Outcome::NotSent(NotSent::ListFailed),
        }
        let label = work.label();
        self.submit_queued(
            &connection,
            thread,
            text,
            Queued {
                label,
                grant: slot.config.grant(),
                recheck: &|conn| same_account(conn, &slot.config),
                status_only: (!slot.config.allow_text_reply).then_some(StatusOnly::Chat),
                context,
            },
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
        to: Queued<'_>,
        work: &WorkGuard,
    ) -> Outcome {
        if let Err(why) = (to.recheck)(connection).and_then(|()| self.write_gate(to.grant)) {
            return Outcome::NotSent(why);
        }
        let Ok(client_id) = platform::uuid_v4() else {
            return Outcome::NotSent(NotSent::LocalError);
        };
        let params = json!({ "threadId": thread, "clientUserMessageId": client_id, "input": codex::input(text) });
        // Keep the correlation ID even when the acknowledgement is lost.
        if to.status_only.is_none() {
            work.sent(thread, &client_id);
        }
        if let Err(why) = self.write_gate(to.grant) {
            return Outcome::NotSent(why);
        }
        if to.context.is_empty() && !self.schedule_enabled() {
            return Outcome::NotSent(NotSent::Revoked);
        }
        let queued = connection.call("thread/queue/add", params, CALL_TIMEOUT);
        if !matches!(queued, Err(CallError::Rpc)) {
            work.accept();
        }
        match queued {
            Ok(r) if codex::queue_ack(&r) => {}
            Err(CallError::Rpc) => return Outcome::NotSent(NotSent::Rejected),
            _ => return Outcome::Unknown(Unknown::NoAck),
        }
        println!("EXISTING_QUEUED");
        work.progress(State::Queued);
        if self.write_gate(to.grant).is_ok() {
            if to.context.is_empty() {
                self.progress_update(
                    to.context,
                    to.label,
                    self.t("Codex 已排队", "queued in Codex"),
                    0,
                );
            } else {
                self.say(to.context, &self.accepted(to.label));
            }
        }
        // Follow by activity, not by a fixed deadline. Only positive evidence
        // for our own request keeps it alive: its turn running, or its
        // submission still listed in the queue. Other turns never count.
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        let mut running = false;
        loop {
            thread::sleep(follow.interval(Instant::now()));
            if stopping() {
                return Outcome::Unknown(Unknown::Stopping);
            }
            let seen = match connection.call(
                "thread/turns/list",
                codex::turns_params(thread),
                CALL_TIMEOUT,
            ) {
                Ok(list) => match codex::correlate(&list, &client_id) {
                    Correlation::Pending => {
                        if codex::ours_in_progress(&list, &client_id) {
                            if !running {
                                running = true;
                                work.progress(State::Running);
                                if self.write_gate(to.grant).is_ok() {
                                    self.progress_update(
                                        to.context,
                                        to.label,
                                        self.t("Codex 开始运行", "Codex started"),
                                        0,
                                    );
                                }
                            }
                            Seen::Active
                        } else if self.still_queued(connection, thread, &client_id) {
                            Seen::Active
                        } else {
                            Seen::Quiet
                        }
                    }
                    Correlation::Completed(answer) => {
                        // A changed account by now keeps the text back,
                        // and says so: that isn't the user's choice.
                        let reply = match to.status_only {
                            Some(why) => Reply::StatusOnly(why),
                            None if (to.recheck)(connection).is_ok() => Reply::Text,
                            None => Reply::Unverified,
                        };
                        return self.finished(reply, answer);
                    }
                    Correlation::Failed => return Outcome::Failed,
                    Correlation::Ambiguous => return Outcome::Unknown(Unknown::Uncorrelated),
                },
                Err(CallError::Closed) => return Outcome::Unknown(Unknown::Disconnected),
                Err(_) => Seen::Error,
            };
            match follow.observe(Instant::now(), seen) {
                Step::Wait => {}
                Step::Notice => {
                    let minutes = follow.elapsed_minutes(Instant::now());
                    if self.write_gate(to.grant).is_ok() {
                        let status = match seen {
                            Seen::Active if running => self.t("运行中", "running"),
                            Seen::Active => self.t("在 Codex 排队", "queued in Codex"),
                            Seen::Quiet | Seen::Error => self.t(
                                "暂时查不到进度，正在重查",
                                "status unavailable, checking again",
                            ),
                        };
                        self.progress_update(to.context, to.label, status, minutes);
                    }
                }
                Step::Lost(why) => return lost_tracking(why),
            }
        }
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
        same_account(&connection, &slot.config).ok()?;
        connection
            .call(
                "thread/turns/list",
                codex::turns_params(thread),
                CALL_TIMEOUT,
            )
            .ok()
    }
}

/// A desktop grant is used only under the Codex account and workspace it
/// was granted for. CLI routes carry no account and are not checked here.
pub(in crate::gateway) fn same_account(
    connection: &Connection,
    route: &Route,
) -> Result<(), NotSent> {
    let Some(expected) = &route.codex_account else {
        return Ok(());
    };
    match read_account_tag(connection) {
        Ok(Some(tag)) if &tag == expected => Ok(()),
        Ok(_) => Err(NotSent::AccountChanged),
        Err(_) => Err(NotSent::VerifyFailed),
    }
}

/// Why following a request had to stop.
pub(in crate::gateway) fn lost_tracking(why: Lost) -> Outcome {
    Outcome::Unknown(match why {
        Lost::NoActivity => Unknown::NoActivity,
        Lost::ReadErrors => Unknown::ReadErrors,
    })
}
