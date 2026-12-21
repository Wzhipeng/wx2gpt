//! Where each inbound message sits in time, relative to what the phone had
//! been shown. Every successful poll is numbered when it returns, before its
//! messages are handed on. A menu, prompt or selection becomes usable only
//! once WeChat confirms it was delivered, and then only for messages from a
//! batch received after that confirmation that were also written after the
//! send began. So a number and the text after it in one batch, or text typed
//! before a menu arrived, can never act on it.

use std::sync::atomic::{AtomicU64, Ordering};

use crate::wechat::Inbound;

/// Server timestamps that land on a whole second may have been rounded down.
const CLOCK_GRAIN_MS: u64 = 1000;

/// When an inbound message was written and which received batch held it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Arrival {
    pub batch: u64,
    pub created_ms: u64,
}

/// What a message must come after: the batches already received when a
/// send was confirmed, and the moment that send began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Boundary {
    batch: u64,
    at_ms: u64,
}

impl Boundary {
    /// Admits everything (the starting state; intake already drops
    /// messages from before the process started).
    pub const OPEN: Boundary = Boundary { batch: 0, at_ms: 0 };

    #[cfg(test)]
    pub fn at(batch: u64, at_ms: u64) -> Boundary {
        Boundary { batch, at_ms }
    }

    /// Received in a later batch and written after the send began. A
    /// whole-second timestamp counts as anywhere within that second.
    pub fn admits(&self, a: Arrival) -> bool {
        let latest = if a.created_ms.is_multiple_of(CLOCK_GRAIN_MS) {
            a.created_ms + (CLOCK_GRAIN_MS - 1)
        } else {
            a.created_ms
        };
        a.batch > self.batch && latest >= self.at_ms
    }
}

/// An inbound message with its intake metadata.
#[derive(Debug, Clone)]
pub(super) struct Envelope {
    pub message: Inbound,
    pub arrival: Arrival,
}

/// Received-batch counter and last successful poll, shared by poller and
/// dispatcher. A poll still waiting has not received anything.
#[derive(Default)]
pub(super) struct Intake {
    received: AtomicU64,
    last_ok_ms: AtomicU64,
}

impl Intake {
    /// Numbers a batch that just returned, before any of it is handled.
    pub fn received(&self, now_ms: u64) -> u64 {
        self.last_ok_ms.store(now_ms, Ordering::SeqCst);
        self.received.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// When the last poll succeeded, if any did.
    pub fn last_ok_ms(&self) -> Option<u64> {
        Some(self.last_ok_ms.load(Ordering::SeqCst)).filter(|ms| *ms > 0)
    }

    /// Taken once a send that began at `sent_ms` is confirmed: every batch
    /// received so far, and anything written before the send, comes before it.
    pub fn after(&self, sent_ms: u64) -> Boundary {
        Boundary {
            batch: self.received.load(Ordering::SeqCst),
            at_ms: sent_ms,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENU_SENT: u64 = 1_800_000_000_123;

    #[test]
    fn a_reply_from_the_poll_waiting_during_the_menu_is_admitted() {
        let intake = Intake::default();
        intake.received(MENU_SENT - 9_000); // batch 1 held the request
                                            // Poll 2 is waiting while the menu goes out and is confirmed.
        let boundary = intake.after(MENU_SENT);
        let batch = intake.received(MENU_SENT + 6_000);
        assert!(boundary.admits(Arrival {
            batch,
            created_ms: MENU_SENT + 5_000
        }));
    }

    #[test]
    fn the_same_batch_never_selects_and_then_acts() {
        let intake = Intake::default();
        let batch = intake.received(MENU_SENT + 6_000);
        // The number in this batch was handled and its reply confirmed.
        let boundary = intake.after(MENU_SENT + 6_100);
        assert!(!boundary.admits(Arrival {
            batch,
            created_ms: MENU_SENT + 6_050
        }));
    }

    #[test]
    fn precise_times_before_the_send_are_refused_rounded_ones_get_a_second() {
        let intake = Intake::default();
        let boundary = intake.after(MENU_SENT);
        let batch = intake.received(MENU_SENT + 60_000);
        assert!(!boundary.admits(Arrival {
            batch,
            created_ms: MENU_SENT - 430
        }));
        // Rounded down to 1_800_000_000_000: could have been written at .123 or later.
        assert!(boundary.admits(Arrival {
            batch,
            created_ms: MENU_SENT - 123
        }));
        assert!(!boundary.admits(Arrival {
            batch,
            created_ms: MENU_SENT - 1_123
        }));
    }

    #[test]
    fn open_admits_everything_received() {
        assert!(Boundary::OPEN.admits(Arrival {
            batch: 1,
            created_ms: 1
        }));
    }
}
