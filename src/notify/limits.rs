//! Duplicate coalescing, quiet hours and flood control, kept in the worker
//! so they hold across separate CLI invocations. Only digests, counts and
//! times are kept in memory; bodies are never stored.

use std::collections::VecDeque;

use crate::platform::local_time::in_window;

/// The same text is sent at most once in this window; repeats are counted
/// and reported with its next send.
pub const DUPLICATE_MS: u64 = 10 * 60 * 1000;
/// Minimum spacing between two sends.
pub const MIN_GAP_MS: u64 = 15 * 1000;
pub const WINDOW_MS: u64 = 60 * 60 * 1000;
/// Sends per hour unless the owner chose otherwise.
pub const DEFAULT_PER_WINDOW: u32 = 10;
/// The highest cap the owner can choose.
pub const MAX_PER_WINDOW: u32 = 20;
/// Distinct texts whose repeats are counted.
const MAX_REPEATS: usize = 16;

/// The owner's saved limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    pub hourly_cap: u32,
    /// Minutes since local midnight, `[start, end)`.
    pub quiet: Option<(u32, u32)>,
}

impl Policy {
    /// Only alerts pass quiet hours.
    pub fn quiet_at(&self, minute: Option<u32>) -> bool {
        match (self.quiet, minute) {
            (Some((start, end)), Some(m)) => in_window(m, start, end),
            // An unreadable clock counts as quiet: hold back, do not guess.
            (Some(_), None) => true,
            (None, _) => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Allow,
    Duplicate,
    TooSoon,
    HourlyLimit,
    Quiet,
}

impl Verdict {
    pub fn code(self) -> &'static str {
        match self {
            Verdict::Allow => "allow",
            Verdict::Duplicate => "duplicate",
            Verdict::TooSoon => "too_soon",
            Verdict::HourlyLimit => "rate_limited",
            Verdict::Quiet => "quiet",
        }
    }
}

#[derive(Default)]
pub struct Limiter {
    /// (time, digest of the sent text if it counts for duplicates)
    sent: VecDeque<(u64, Option<[u8; 32]>)>,
    /// Suppressed repeats per text, reported with its next send.
    repeats: VecDeque<([u8; 32], u32)>,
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

    /// Duplicates first (they are counted), then spacing and the hourly cap.
    pub fn check(&mut self, digest: &[u8; 32], now: u64, cap: u32) -> Verdict {
        self.prune(now);
        if self
            .sent
            .iter()
            .any(|(at, d)| d.as_ref() == Some(digest) && now.saturating_sub(*at) < DUPLICATE_MS)
        {
            self.count_repeat(digest);
            return Verdict::Duplicate;
        }
        if self
            .sent
            .back()
            .is_some_and(|(at, _)| now.saturating_sub(*at) < MIN_GAP_MS)
        {
            return Verdict::TooSoon;
        }
        if self.sent.len() >= cap.clamp(1, MAX_PER_WINDOW) as usize {
            return Verdict::HourlyLimit;
        }
        Verdict::Allow
    }

    fn count_repeat(&mut self, digest: &[u8; 32]) {
        match self.repeats.iter_mut().find(|(d, _)| d == digest) {
            Some((_, n)) => *n = n.saturating_add(1),
            None => {
                if self.repeats.len() >= MAX_REPEATS {
                    self.repeats.pop_front();
                }
                self.repeats.push_back((*digest, 1));
            }
        }
    }

    /// Repeats suppressed since this text was last sent; resets the count.
    pub fn take_repeats(&mut self, digest: &[u8; 32]) -> u32 {
        match self.repeats.iter().position(|(d, _)| d == digest) {
            Some(i) => self.repeats.remove(i).map_or(0, |(_, n)| n),
            None => 0,
        }
    }

    /// Every attempt counts against the rate. Only accepted or uncertain
    /// sends block the same text, so an outright failure may be retried
    /// later, while an uncertain one never is.
    pub fn record(&mut self, digest: Option<[u8; 32]>, now: u64) {
        self.sent.push_back((now, digest));
    }
}
