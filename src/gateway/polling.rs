//! Long polling, durable message claims and bounded backoff.

use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::{Duration, Instant};

use crate::platform;
use crate::wechat::checkpoint::CheckpointStore;
use crate::wechat::{self, Client, PollError};

use super::intake::{Arrival, Envelope, Intake};
use super::runtime::{health, stopping};

const POLL_TIMEOUT: Duration = Duration::from_secs(45);
pub(super) const POLL_BACKOFF: Duration = Duration::from_secs(5);
pub(super) const MAX_OFFLINE_BACKOFF: Duration = Duration::from_secs(60);

const MAX_BUSINESS_ERRORS: u32 = 3;
pub(super) const BINDING_REJECTED: &str = "WeChat binding rejected by the server";

/// Capped exponential backoff for transient polling failures.
pub(super) fn next_backoff(current: Duration) -> Duration {
    (current * 2).min(MAX_OFFLINE_BACKOFF)
}

fn sleep_unless_stopping(d: Duration) {
    let end = Instant::now() + d;
    while !stopping() && Instant::now() < end {
        thread::sleep(Duration::from_millis(200));
    }
}

/// Long-poller: validate, claim durably with the next cursor, then hand off
/// with the number of the batch that held each message.
pub(super) fn poll_loop(
    client: &Client,
    mut store: CheckpointStore,
    tx: &SyncSender<Envelope>,
    (intake, started): (&Intake, u64),
) -> &'static str {
    let account = client.account();
    let mut business_errors = 0;
    let mut online: Option<bool> = None;
    let mut backoff = POLL_BACKOFF;
    let set_online = |state: bool, online: &mut Option<bool>| {
        if *online != Some(state) {
            *online = Some(state);
            health(if state { "online" } else { "offline" });
        }
    };
    loop {
        if stopping() {
            return "stopped";
        }
        let cursor = store.cursor().to_owned();
        let polled = client.poll(&cursor, POLL_TIMEOUT);
        if stopping() {
            return "stopped";
        }
        match polled {
            Ok(updates) => {
                backoff = POLL_BACKOFF;
                business_errors = 0;
                set_online(true, &mut online);
                let now = platform::now_ms();
                let received = intake.received(now);
                let claimed = |k: &str| store.is_claimed(k);
                let mut batch = wechat::select_new(
                    &updates.msgs,
                    &account.owner,
                    &account.bot,
                    &claimed,
                    now,
                    started,
                );
                if !batch.is_empty() {
                    let room = store.room(now);
                    if batch.len() > room {
                        // Over dedup capacity: reject the excess without side effects.
                        println!("INTAKE_REJECTED {}", batch.len() - room);
                        batch.truncate(room);
                    }
                }
                let next_cursor = updates.cursor.filter(|c| *c != cursor);
                if !batch.is_empty() || next_cursor.is_some() {
                    let keys: Vec<String> = batch.iter().map(|(k, _)| k.clone()).collect();
                    if store.commit(&keys, next_cursor.as_deref(), now).is_err() {
                        return "state write failed; stopped before handling messages";
                    }
                }
                for (_, message) in batch {
                    let arrival = Arrival {
                        batch: received,
                        created_ms: message.create_ms,
                    };
                    if stopping() || tx.send(Envelope { message, arrival }).is_err() {
                        return "stopped";
                    }
                }
            }
            // A read timeout is normal during a long poll, but cannot prove a connection.
            Err(PollError::Timeout) => {}
            Err(PollError::Transient) => {
                // Reads are safe to repeat; back off with a cap, reset on success.
                set_online(false, &mut online);
                sleep_unless_stopping(backoff);
                backoff = next_backoff(backoff);
            }
            Err(PollError::Business) => {
                set_online(false, &mut online);
                business_errors += 1;
                if business_errors >= MAX_BUSINESS_ERRORS {
                    return BINDING_REJECTED;
                }
                sleep_unless_stopping(POLL_BACKOFF);
            }
            Err(PollError::Rejected) => return BINDING_REJECTED,
        }
    }
}
