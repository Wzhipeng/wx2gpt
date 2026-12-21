//! Opt-in memory of today's Dot messages, for the phone inbox. Only short,
//! already filtered excerpts of confirmed `wx_reply` deliveries, at most 20,
//! in memory. A new local day, a clock rollback, a time zone change, a lost
//! connection, a restart or turning the option off clears them.

use std::collections::VecDeque;

use crate::platform::local_time::LocalTime;

pub const MAX_EXCERPTS: usize = 20;
pub const MAX_EXCERPT_CHARS: usize = 120;
pub const MAX_TITLE_CHARS: usize = 16;

/// One remembered Dot message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Excerpt {
    pub id: u64,
    /// Local day it belongs to.
    pub day: i64,
    /// Unix seconds when it was delivered.
    pub at: u64,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Excerpts {
    items: VecDeque<Excerpt>,
    next_id: u64,
    /// Local day and UTC offset the items belong to.
    day: Option<(i64, i64)>,
    /// Unix seconds of the first excerpt kept today (coverage start).
    since: Option<u64>,
    last_secs: u64,
}

impl Excerpts {
    /// Clears everything if the local day or time zone changed or the clock
    /// went backwards. Returns whether something was cleared.
    pub fn check(&mut self, now_secs: u64, local: Option<LocalTime>) -> bool {
        let day = local.map(|t| (t.day, t.offset));
        let rolled_back = now_secs < self.last_secs;
        let moved = self.day.is_some() && self.day != day;
        self.last_secs = now_secs;
        self.day = day;
        if !(rolled_back || moved || day.is_none()) {
            return false;
        }
        let had = !self.items.is_empty();
        self.clear();
        had
    }

    /// Adds one excerpt for today, dropping the oldest beyond the limit.
    pub fn add(&mut self, title: String, text: String, now_secs: u64, local: Option<LocalTime>) {
        self.check(now_secs, local);
        let Some((day, _)) = self.day else {
            return;
        };
        self.next_id += 1;
        self.items.push_front(Excerpt {
            id: self.next_id,
            day,
            at: now_secs,
            title,
            text,
        });
        self.items.truncate(MAX_EXCERPTS);
        self.since.get_or_insert(now_secs);
    }

    /// Newest first.
    pub fn list(&self) -> Vec<Excerpt> {
        self.items.iter().cloned().collect()
    }

    /// Whether an excerpt still belongs to the current day.
    pub fn current(&self, excerpt: &Excerpt) -> bool {
        self.day.is_some_and(|(day, _)| day == excerpt.day)
            && self.items.iter().any(|e| e.id == excerpt.id)
    }

    /// When today's remembering started, if anything was kept.
    pub fn since(&self) -> Option<u64> {
        self.since
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64, offset: i64) -> Option<LocalTime> {
        Some(LocalTime {
            day,
            minute: 600,
            offset,
        })
    }

    #[test]
    fn bounded_and_newest_first() {
        let mut e = Excerpts::default();
        for i in 0..25 {
            e.add(format!("t{i}"), "x".into(), 100 + i, at(1, 0));
        }
        let list = e.list();
        assert_eq!(list.len(), MAX_EXCERPTS);
        assert_eq!(list[0].title, "t24");
        assert_eq!(e.since(), Some(100));
        assert!(e.current(&list[0]));
    }

    #[test]
    fn midnight_rollback_and_time_zone_clear() {
        let mut e = Excerpts::default();
        e.add("a".into(), "x".into(), 1_000, at(1, 0));
        let first = e.list()[0].clone();
        assert!(e.check(2_000, at(2, 0)), "new day");
        assert!(!e.current(&first));
        e.add("b".into(), "x".into(), 2_000, at(2, 0));
        assert!(e.check(1_500, at(2, 0)), "clock rollback");
        e.add("c".into(), "x".into(), 2_100, at(2, 0));
        assert!(e.check(2_200, at(2, 3600)), "time zone");
        assert!(e.list().is_empty());
        assert!(!e.check(2_300, at(2, 3600)));
    }
}
