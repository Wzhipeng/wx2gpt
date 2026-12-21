//! Wall and monotonic time together, so neither a clock change nor a
//! sleep can stretch a timeout.

use std::time::{Duration, Instant, SystemTime};

/// A point in time. Sleep, expiry and clock rollback all invalidate it.
#[derive(Debug, Clone, Copy)]
pub(in crate::gateway) struct Stamp {
    wall: SystemTime,
    mono: Instant,
}

impl Stamp {
    pub fn now() -> Stamp {
        Stamp {
            wall: SystemTime::now(),
            mono: Instant::now(),
        }
    }

    pub fn fresh(&self, ttl: Duration, now: Stamp) -> bool {
        now.wall
            .duration_since(self.wall)
            .is_ok_and(|age| age < ttl)
            && now.mono.saturating_duration_since(self.mono) < ttl
    }

    pub fn remaining_minutes(&self, ttl: Duration, now: Stamp) -> u64 {
        let age = now
            .wall
            .duration_since(self.wall)
            .unwrap_or(ttl)
            .max(now.mono.saturating_duration_since(self.mono));
        ttl.saturating_sub(age).as_secs().div_ceil(60)
    }

    /// Wall-clock seconds since the Unix epoch, if the clock is sane.
    pub fn unix_secs(&self) -> Option<u64> {
        self.wall
            .duration_since(SystemTime::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs())
    }

    /// This moment, `secs` earlier.
    pub fn ago(&self, secs: u64) -> Stamp {
        let by = Duration::from_secs(secs);
        Stamp {
            wall: self.wall.checked_sub(by).unwrap_or(self.wall),
            mono: self.mono.checked_sub(by).unwrap_or(self.mono),
        }
    }

    /// The clock went backwards since this stamp.
    pub fn rolled_back(&self, now: Stamp) -> bool {
        now.wall.duration_since(self.wall).is_err()
    }

    #[cfg(test)]
    pub fn shifted(&self, by: Duration, back: bool) -> Stamp {
        if back {
            Stamp {
                wall: self.wall - by,
                mono: self.mono,
            }
        } else {
            Stamp {
                wall: self.wall + by,
                mono: self.mono + by,
            }
        }
    }
}
