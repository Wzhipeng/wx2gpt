//! The Mac's local calendar time, for daily summaries, quiet hours and the
//! Dot day boundary. Only dates and minutes leave this module.

/// A local wall-clock reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    /// Days since 1970-01-01 in local time: changes exactly at local midnight.
    pub day: i64,
    /// Minutes since local midnight, 0..1440.
    pub minute: u32,
    /// Offset from UTC in seconds. A change means the time zone changed.
    pub offset: i64,
}

impl LocalTime {
    /// Reads the local time for `unix_secs`. `None` if the C library cannot.
    pub fn at(unix_secs: u64) -> Option<LocalTime> {
        let t = libc::time_t::try_from(unix_secs).ok()?;
        // SAFETY: `localtime_r` writes only into the provided struct.
        let mut tm: libc::tm = unsafe { std::mem::zeroed() };
        let ok = unsafe { !libc::localtime_r(&t, &mut tm).is_null() };
        if !ok {
            return None;
        }
        let offset = tm.tm_gmtoff as i64;
        let local = unix_secs as i64 + offset;
        Some(LocalTime {
            day: local.div_euclid(86_400),
            minute: (local.rem_euclid(86_400) / 60) as u32,
            offset,
        })
    }

    pub fn now() -> Option<LocalTime> {
        LocalTime::at(super::now_ms() / 1000)
    }

    /// `HH:MM`.
    pub fn clock(&self) -> String {
        format!("{:02}:{:02}", self.minute / 60, self.minute % 60)
    }
}

/// `HH:MM` of a Unix time in local time, or an empty string.
pub fn clock_at(unix_secs: u64) -> String {
    LocalTime::at(unix_secs).map_or_else(String::new, |t| t.clock())
}

/// Whether `minute` (since midnight) falls in the window `[start, end)`,
/// which may wrap past midnight. An empty window (start == end) is never in.
pub fn in_window(minute: u32, start: u32, end: u32) -> bool {
    if start <= end {
        (start..end).contains(&minute)
    } else {
        minute >= start || minute < end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_wrap_past_midnight() {
        assert!(in_window(23 * 60, 22 * 60, 7 * 60));
        assert!(in_window(6 * 60 + 59, 22 * 60, 7 * 60));
        assert!(!in_window(7 * 60, 22 * 60, 7 * 60));
        assert!(in_window(12 * 60, 9 * 60, 18 * 60));
        assert!(!in_window(18 * 60, 9 * 60, 18 * 60));
        assert!(!in_window(0, 5, 5));
    }

    #[test]
    fn local_days_are_consistent() {
        let now = LocalTime::now().expect("local time");
        assert!(now.minute < 1440);
        let secs = crate::platform::now_ms() / 1000;
        let earlier = LocalTime::at(secs - u64::from(now.minute) * 60).expect("earlier");
        assert_eq!(earlier.minute, 0);
        assert_eq!(clock_at(secs - u64::from(now.minute) * 60), "00:00");
    }
}
