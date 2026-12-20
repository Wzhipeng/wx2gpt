//! Duplicate suppression and flood control, kept in the worker so they hold
//! across separate CLI invocations. Only digests and times are kept in memory;
//! bodies are never stored.

use std::collections::VecDeque;

/// The same text is sent at most once in this window.
pub const DUPLICATE_MS: u64 = 10 * 60 * 1000;
/// Minimum spacing between two sends.
pub const MIN_GAP_MS: u64 = 15 * 1000;
pub const WINDOW_MS: u64 = 60 * 60 * 1000;
pub const MAX_PER_WINDOW: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Duplicate,
    TooSoon,
    HourlyLimit,
}

impl Verdict {
    pub fn code(self) -> &'static str {
        match self {
            Verdict::Allow => "allow",
            Verdict::Duplicate => "duplicate",
            Verdict::TooSoon => "too_soon",
            Verdict::HourlyLimit => "rate_limited",
        }
    }
}

#[derive(Default)]
pub struct Limiter {
    /// (time, digest of the sent text if it counts for duplicates)
    sent: VecDeque<(u64, Option<[u8; 32]>)>,
}

impl Limiter {
    fn prune(&mut self, now: u64) {
        while self
            .sent
            .front()
            .is_some_and(|(at, _)| now.saturating_sub(*at) >= WINDOW_MS)
        {
            self.sent.pop_front();
        }
    }

    pub fn check(&mut self, digest: &[u8; 32], now: u64) -> Verdict {
        self.prune(now);
        if self
            .sent
            .iter()
            .any(|(at, d)| d.as_ref() == Some(digest) && now.saturating_sub(*at) < DUPLICATE_MS)
        {
            return Verdict::Duplicate;
        }
        if self
            .sent
            .back()
            .is_some_and(|(at, _)| now.saturating_sub(*at) < MIN_GAP_MS)
        {
            return Verdict::TooSoon;
        }
        if self.sent.len() >= MAX_PER_WINDOW {
            return Verdict::HourlyLimit;
        }
        Verdict::Allow
    }

    /// Every attempt counts against the rate. Only accepted or uncertain
    /// sends block the same text, so an outright failure may be retried
    /// later, while an uncertain one never is.
    pub fn record(&mut self, digest: Option<[u8; 32]>, now: u64) {
        self.sent.push_back((now, digest));
    }
}
