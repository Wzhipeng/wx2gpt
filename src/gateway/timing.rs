//! User preferences for conversation timing and menus, plus the rules for
//! following a long-running request without an absolute deadline.
//!
//! Preferences never widen access. A change applies to new menus, new
//! selections and the next accepted question or finished result; a menu or
//! prompt keeps the values it was created with. Missing or out-of-range
//! persisted values fall back to the defaults.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::platform::lock;

pub const IDLE_MINUTES: (u32, u32, u32) = (1, 15, 240);
pub const MENU_MINUTES: (u32, u32, u32) = (1, 5, 15);
pub const PAGE_SIZE: (u32, u32, u32) = (3, 8, 12);
/// Still-working notice: 0 means off, otherwise this range.
pub const NOTICE_MINUTES: (u32, u32, u32) = (2, 2, 120);
/// A rename confirmation never lives longer than this.
pub const MAX_CONFIRM: Duration = Duration::from_secs(5 * 60);

fn in_range(v: u32, (lo, _, hi): (u32, u32, u32)) -> bool {
    (lo..=hi).contains(&v)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Timing {
    /// A selected conversation ends after this many idle minutes.
    pub idle_minutes: u32,
    /// Numbered menus and input prompts expire after this many minutes.
    pub menu_minutes: u32,
    /// Conversations per menu page.
    pub page_size: u32,
    /// Progress interval in minutes. Zero disables periodic updates.
    pub notice_minutes: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            idle_minutes: IDLE_MINUTES.1,
            menu_minutes: MENU_MINUTES.1,
            page_size: PAGE_SIZE.1,
            notice_minutes: NOTICE_MINUTES.1,
        }
    }
}

impl Timing {
    pub fn valid(&self) -> bool {
        in_range(self.idle_minutes, IDLE_MINUTES)
            && in_range(self.menu_minutes, MENU_MINUTES)
            && in_range(self.page_size, PAGE_SIZE)
            && (self.notice_minutes == 0 || in_range(self.notice_minutes, NOTICE_MINUTES))
    }

    /// Each invalid field is replaced by its default.
    pub fn sanitized(self) -> Timing {
        let d = Timing::default();
        Timing {
            idle_minutes: if in_range(self.idle_minutes, IDLE_MINUTES) {
                self.idle_minutes
            } else {
                d.idle_minutes
            },
            menu_minutes: if in_range(self.menu_minutes, MENU_MINUTES) {
                self.menu_minutes
            } else {
                d.menu_minutes
            },
            page_size: if in_range(self.page_size, PAGE_SIZE) {
                self.page_size
            } else {
                d.page_size
            },
            notice_minutes: if self.notice_minutes == 0
                || in_range(self.notice_minutes, NOTICE_MINUTES)
            {
                self.notice_minutes
            } else {
                d.notice_minutes
            },
        }
    }

    pub fn idle(&self) -> Duration {
        Duration::from_secs(u64::from(self.idle_minutes) * 60)
    }

    pub fn menu(&self) -> Duration {
        Duration::from_secs(u64::from(self.menu_minutes) * 60)
    }

    /// Rename confirmations: the menu timeout, but never above 5 minutes.
    pub fn confirm(&self) -> Duration {
        self.menu().min(MAX_CONFIRM)
    }

    pub fn page(&self) -> usize {
        self.page_size as usize
    }

    pub fn notice(&self) -> Option<Duration> {
        (self.notice_minutes > 0).then(|| Duration::from_secs(u64::from(self.notice_minutes) * 60))
    }

    /// `TIMING idle menu page notice`, the line the Mac app sends to a
    /// running worker after the preferences were saved.
    pub fn to_line(self) -> String {
        format!(
            "TIMING {} {} {} {}\n",
            self.idle_minutes, self.menu_minutes, self.page_size, self.notice_minutes
        )
    }

    pub fn parse_line(line: &str) -> Option<Timing> {
        let rest = line.trim_end().strip_prefix("TIMING ")?;
        let v: Vec<u32> = rest
            .split(' ')
            .map(|p| p.parse().ok())
            .collect::<Option<_>>()?;
        let [idle_minutes, menu_minutes, page_size, notice_minutes] = v.as_slice() else {
            return None;
        };
        let t = Timing {
            idle_minutes: *idle_minutes,
            menu_minutes: *menu_minutes,
            page_size: *page_size,
            notice_minutes: *notice_minutes,
        };
        t.valid().then_some(t)
    }
}

/// The preferences of this process. Read at each point of use, so a saved
/// change reaches the running gateway without restarting work.
static CURRENT: Mutex<Option<Timing>> = Mutex::new(None);

pub fn current() -> Timing {
    lock(&CURRENT).unwrap_or_default()
}

/// Startup value from the profile. Never overrides a newer value the app
/// sent meanwhile (the worker reads stdin while the Keychain may block).
pub fn init_current(t: Timing) {
    let mut current = lock(&CURRENT);
    if current.is_none() {
        *current = Some(t.sanitized());
    }
}

/// Installs new preferences. Invalid values are ignored.
pub fn set_current(t: Timing) -> bool {
    if t.valid() {
        *lock(&CURRENT) = Some(t);
    }
    t.valid()
}

/// A queued request with no visible activity for this long is given up.
pub const MAX_UNSEEN: Duration = Duration::from_secs(30 * 60);
/// Consecutive failed status reads before tracking is given up.
pub const MAX_READ_ERRORS: u32 = 20;

/// What one status read showed about a request we are following.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Seen {
    /// Our own request is visibly in progress: its turn is running, or its
    /// submission is still listed in the queue. Other turns never count.
    Active,
    /// Nothing visibly running (not started yet, or an unclear state).
    Quiet,
    /// The status read failed.
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Wait,
    /// Report the observed status, including an unconfirmed state.
    Notice,
    /// Stop following; the result is unknown.
    Lost(Lost),
}

/// Why following stopped. Verified activity never ends it: there is no
/// overall time limit, only limits for states that cannot be confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    NoActivity,
    ReadErrors,
}

/// Follows one accepted request by activity instead of a fixed deadline.
#[derive(Debug)]
pub struct Follow {
    started: Instant,
    last_active: Instant,
    errors: u32,
    notice: Option<Duration>,
    last_notice: Instant,
}

impl Follow {
    pub fn new(now: Instant, notice: Option<Duration>) -> Follow {
        Follow {
            started: now,
            last_active: now,
            errors: 0,
            notice,
            last_notice: now,
        }
    }

    pub fn elapsed(&self, now: Instant) -> Duration {
        now.saturating_duration_since(self.started)
    }

    pub fn elapsed_minutes(&self, now: Instant) -> u64 {
        self.elapsed(now).as_secs() / 60
    }

    pub fn observe(&mut self, now: Instant, seen: Seen) -> Step {
        match seen {
            Seen::Active => {
                self.last_active = now;
                self.errors = 0;
            }
            Seen::Quiet => self.errors = 0,
            Seen::Error => self.errors += 1,
        }
        if self.errors >= MAX_READ_ERRORS {
            return Step::Lost(Lost::ReadErrors);
        }
        if now.saturating_duration_since(self.last_active) >= MAX_UNSEEN {
            return Step::Lost(Lost::NoActivity);
        }
        // Skip missed ticks after sleep. A notice describes the current
        // observation and never counts as evidence the job is alive.
        if self
            .notice
            .is_some_and(|interval| now.saturating_duration_since(self.last_notice) >= interval)
        {
            self.last_notice = now;
            Step::Notice
        } else {
            Step::Wait
        }
    }

    /// Poll gently: every 3 s at first, every 15 s after 10 minutes.
    pub fn interval(&self, now: Instant) -> Duration {
        if now.saturating_duration_since(self.started) < Duration::from_secs(600) {
            Duration::from_secs(3)
        } else {
            Duration::from_secs(15)
        }
    }
}

/// Start and end of one turn, in Unix seconds, as Codex reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnTimes {
    pub started: Option<u64>,
    pub completed: Option<u64>,
    pub in_progress: bool,
}

/// Whether activity in the selected conversation provably covered the idle
/// deadline of an expired selection. Returns the moment the new idle period
/// starts (Unix seconds): now for a turn still running, or the end of a
/// turn that finished after the deadline and less than one idle period ago.
/// A turn must have started no later than the deadline: activity that began
/// after expiry never grants anything. Missing or inconsistent timestamps
/// and a clock earlier than the deadline prove nothing.
pub fn covered_deadline(
    turns: &[TurnTimes],
    deadline: u64,
    idle_secs: u64,
    now: u64,
) -> Option<u64> {
    if now < deadline {
        return None;
    }
    turns
        .iter()
        .filter_map(|t| {
            let started = t.started?;
            if started > deadline || started > now {
                return None;
            }
            match (t.in_progress, t.completed) {
                (true, None) => Some(now),
                (false, Some(done))
                    if done >= deadline
                        && done >= started
                        && done <= now
                        && now < done + idle_secs =>
                {
                    Some(done)
                }
                _ => None,
            }
        })
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: Duration = Duration::from_secs(60);

    #[test]
    fn defaults_bounds_and_old_profiles() {
        let d = Timing::default();
        assert_eq!((d.idle_minutes, d.menu_minutes, d.page_size), (15, 5, 8));
        assert_eq!(d.notice(), Some(2 * MIN));
        assert_eq!(
            Timing {
                notice_minutes: 0,
                ..d
            }
            .notice(),
            None
        );
        assert!(d.valid());
        // Old profile: no fields at all.
        let old: Timing = serde_json::from_str("{}").unwrap();
        assert_eq!(old, d);
        let partial: Timing = serde_json::from_str(r#"{"idle_minutes":60}"#).unwrap();
        assert_eq!(partial.idle_minutes, 60);
        assert_eq!(partial.page_size, 8);
        for bad in [
            Timing {
                idle_minutes: 0,
                ..d
            },
            Timing {
                idle_minutes: 241,
                ..d
            },
            Timing {
                menu_minutes: 16,
                ..d
            },
            Timing { page_size: 2, ..d },
            Timing { page_size: 13, ..d },
            Timing {
                notice_minutes: 1,
                ..d
            },
            Timing {
                notice_minutes: 121,
                ..d
            },
        ] {
            assert!(!bad.valid(), "{bad:?}");
            assert!(bad.sanitized().valid());
        }
        let edge = Timing {
            idle_minutes: 240,
            menu_minutes: 15,
            page_size: 12,
            notice_minutes: 5,
        };
        assert!(edge.valid());
        assert_eq!(edge.sanitized(), edge);
        assert_eq!(edge.confirm(), MAX_CONFIRM);
        assert_eq!(
            Timing {
                menu_minutes: 2,
                ..d
            }
            .confirm(),
            2 * MIN
        );
        let mixed = Timing {
            idle_minutes: 999,
            ..edge
        };
        assert_eq!(
            mixed.sanitized(),
            Timing {
                idle_minutes: 15,
                ..edge
            }
        );
    }

    #[test]
    fn startup_value_never_overrides_a_newer_update() {
        let _g = lock(&TEST_SERIAL);
        let newer = Timing {
            idle_minutes: 42,
            ..Timing::default()
        };
        *lock(&CURRENT) = None;
        // The app sent an update before the worker finished starting.
        assert!(set_current(newer));
        init_current(Timing::default());
        assert_eq!(current(), newer);
        // Without an update, startup installs the profile value.
        *lock(&CURRENT) = None;
        init_current(Timing {
            idle_minutes: 999,
            ..newer
        });
        assert_eq!(current().idle_minutes, 15, "sanitized");
        // Later updates still apply; invalid ones are ignored.
        assert!(set_current(newer));
        assert!(!set_current(Timing {
            page_size: 1,
            ..newer
        }));
        assert_eq!(current(), newer);
        *lock(&CURRENT) = None;
    }

    /// `CURRENT` is process-wide.
    static TEST_SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn worker_lines_round_trip_and_reject_bad_values() {
        let t = Timing {
            idle_minutes: 30,
            menu_minutes: 3,
            page_size: 5,
            notice_minutes: 20,
        };
        assert_eq!(Timing::parse_line(&t.to_line()), Some(t));
        for bad in [
            "TIMING 0 5 8 0",
            "TIMING 15 5 8",
            "TIMING 15 5 8 0 1",
            "TIMING 15 5 8 x",
            "DOT 15 5 8 0",
        ] {
            assert_eq!(Timing::parse_line(bad), None, "{bad}");
        }
    }

    #[test]
    fn follow_has_no_fixed_deadline_while_active() {
        let t0 = Instant::now();
        let mut f = Follow::new(t0, None);
        // Two days of confirmed work: never cut off.
        for m in 1..=48 * 60 {
            assert_eq!(f.observe(t0 + MIN * m, Seen::Active), Step::Wait);
        }
    }

    #[test]
    fn follow_gives_up_without_activity_or_on_read_errors() {
        let t0 = Instant::now();
        let mut f = Follow::new(t0, None);
        assert_eq!(f.observe(t0 + 29 * MIN, Seen::Quiet), Step::Wait);
        assert_eq!(
            f.observe(t0 + 30 * MIN, Seen::Quiet),
            Step::Lost(Lost::NoActivity)
        );
        // Queue delay: quiet first, then running, keeps it alive.
        let mut q = Follow::new(t0, None);
        assert_eq!(q.observe(t0 + 20 * MIN, Seen::Quiet), Step::Wait);
        assert_eq!(q.observe(t0 + 25 * MIN, Seen::Active), Step::Wait);
        assert_eq!(q.observe(t0 + 50 * MIN, Seen::Quiet), Step::Wait);
        let mut e = Follow::new(t0, None);
        for i in 1..MAX_READ_ERRORS {
            assert_eq!(e.observe(t0 + MIN * i, Seen::Error), Step::Wait);
        }
        assert_eq!(
            e.observe(t0 + 30 * MIN - MIN, Seen::Error),
            Step::Lost(Lost::ReadErrors)
        );
    }

    #[test]
    fn only_activity_spanning_the_deadline_counts() {
        let d = 10_000;
        let idle = 900;
        let running = |started| TurnTimes {
            started: Some(started),
            completed: None,
            in_progress: true,
        };
        let done = |started, completed| TurnTimes {
            started: Some(started),
            completed: Some(completed),
            in_progress: false,
        };
        // Running across the deadline.
        assert_eq!(
            covered_deadline(&[running(d - 60)], d, idle, d + 30),
            Some(d + 30)
        );
        assert_eq!(
            covered_deadline(&[running(d)], d, idle, d + 30),
            Some(d + 30)
        );
        // A turn that started after expiry (e.g. the next day) grants nothing.
        assert_eq!(
            covered_deadline(&[running(d + 1)], d, idle, d + 86_400),
            None
        );
        // Finished after the deadline, within one idle period.
        assert_eq!(
            covered_deadline(&[done(d - 60, d + 100)], d, idle, d + 500),
            Some(d + 100)
        );
        assert_eq!(
            covered_deadline(&[done(d - 60, d + 100)], d, idle, d + 100 + idle),
            None
        );
        // Finished before the deadline: the selection really idled out.
        assert_eq!(
            covered_deadline(&[done(d - 600, d - 1)], d, idle, d + 5),
            None
        );
        // Missing or inconsistent timestamps, clock before the deadline.
        let unknown = TurnTimes {
            started: None,
            completed: None,
            in_progress: true,
        };
        assert_eq!(covered_deadline(&[unknown], d, idle, d + 5), None);
        assert_eq!(
            covered_deadline(&[done(d - 60, d - 100)], d, idle, d + 5),
            None
        );
        assert_eq!(
            covered_deadline(&[done(d - 60, d + 10_000)], d, idle, d + 5),
            None
        );
        assert_eq!(covered_deadline(&[running(d - 60)], d, idle, d - 1), None);
        assert_eq!(covered_deadline(&[], d, idle, d + 5), None);
    }

    #[test]
    fn periodic_updates_do_not_mask_unconfirmed_states_or_catch_up_after_sleep() {
        let t0 = Instant::now();
        let mut f = Follow::new(t0, Some(10 * MIN));
        assert_eq!(f.observe(t0 + 9 * MIN, Seen::Active), Step::Wait);
        assert_eq!(f.observe(t0 + 10 * MIN, Seen::Quiet), Step::Notice);
        assert_eq!(f.observe(t0 + 11 * MIN, Seen::Active), Step::Wait);
        assert_eq!(f.observe(t0 + 20 * MIN, Seen::Active), Step::Notice);
        assert_eq!(f.observe(t0 + 59 * MIN, Seen::Active), Step::Notice);
        assert_eq!(f.observe(t0 + 60 * MIN, Seen::Active), Step::Wait);
        assert_eq!(f.observe(t0 + 69 * MIN, Seen::Error), Step::Notice);
        assert_eq!(
            f.observe(t0 + 90 * MIN, Seen::Quiet),
            Step::Lost(Lost::NoActivity)
        );
        assert_eq!(f.elapsed_minutes(t0 + 12 * MIN), 12);
        assert_eq!(f.interval(t0), Duration::from_secs(3));
        assert_eq!(f.interval(t0 + 11 * MIN), Duration::from_secs(15));
    }
}
