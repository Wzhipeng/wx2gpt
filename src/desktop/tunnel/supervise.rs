//! When to start the helper again and when to stop asking the cloud.
//! Pure: the caller feeds it observations and monotonic milliseconds.

use super::health::Cloud;

/// Waits before each automatic restart; after the last one, the helper
/// stays stopped until the user chooses Try Again.
pub const BACKOFF_MS: [u64; 3] = [5_000, 30_000, 120_000];
/// A refusal (key, permission, tunnel) that lasts this long stops the
/// helper: retrying cannot fix it and would only repeat failed requests.
pub const REFUSAL_MS: u64 = 20_000;
/// Connected this long: earlier failures are forgotten.
pub const SETTLED_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Retry {
    failures: usize,
    next_at: u64,
}

impl Retry {
    pub fn may_start(&self, now: u64) -> bool {
        self.failures <= BACKOFF_MS.len() && now >= self.next_at
    }

    /// No more automatic restarts.
    pub fn exhausted(&self) -> bool {
        self.failures > BACKOFF_MS.len()
    }

    pub fn failed(&mut self, now: u64) {
        self.failures += 1;
        let wait = BACKOFF_MS.get(self.failures - 1).copied().unwrap_or(0);
        self.next_at = now.saturating_add(wait);
    }
}

/// Follows one running helper's reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Watch {
    refused_since: Option<(Cloud, u64)>,
    connected_since: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Keep,
    /// Connected long enough: reset the restart budget.
    Settled,
    /// Stop the helper and show this refusal until the user acts.
    GiveUp(Cloud),
}

impl Watch {
    pub fn observe(&mut self, cloud: Cloud, now: u64) -> Verdict {
        let refusal = matches!(
            cloud,
            Cloud::KeyRejected | Cloud::NoPermission | Cloud::TunnelNotFound
        );
        if cloud == Cloud::Connected {
            self.refused_since = None;
            let since = *self.connected_since.get_or_insert(now);
            return if now.saturating_sub(since) >= SETTLED_MS {
                Verdict::Settled
            } else {
                Verdict::Keep
            };
        }
        self.connected_since = None;
        if !refusal {
            self.refused_since = None;
            return Verdict::Keep;
        }
        match self.refused_since {
            Some((same, since)) if same == cloud => {
                if now.saturating_sub(since) >= REFUSAL_MS {
                    Verdict::GiveUp(cloud)
                } else {
                    Verdict::Keep
                }
            }
            _ => {
                self.refused_since = Some((cloud, now));
                Verdict::Keep
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restarts_are_bounded_and_spaced() {
        let mut r = Retry::default();
        assert!(r.may_start(0));
        let mut now = 0;
        for wait in BACKOFF_MS {
            r.failed(now);
            assert!(!r.may_start(now + wait - 1));
            assert!(r.may_start(now + wait));
            now += wait;
        }
        r.failed(now);
        assert!(r.exhausted());
        assert!(!r.may_start(now + 10 * 60 * 1000));
    }

    #[test]
    fn a_lasting_refusal_stops_the_helper() {
        let mut w = Watch::default();
        assert_eq!(w.observe(Cloud::Starting, 0), Verdict::Keep);
        assert_eq!(w.observe(Cloud::KeyRejected, 1_000), Verdict::Keep);
        assert_eq!(
            w.observe(Cloud::KeyRejected, 1_000 + REFUSAL_MS - 1),
            Verdict::Keep
        );
        assert_eq!(
            w.observe(Cloud::KeyRejected, 1_000 + REFUSAL_MS),
            Verdict::GiveUp(Cloud::KeyRejected)
        );
        // A different refusal starts its own clock; going offline is no refusal.
        let mut w = Watch::default();
        w.observe(Cloud::KeyRejected, 0);
        assert_eq!(w.observe(Cloud::TunnelNotFound, REFUSAL_MS), Verdict::Keep);
        assert_eq!(w.observe(Cloud::Unreachable, 3 * REFUSAL_MS), Verdict::Keep);
        assert_eq!(w.observe(Cloud::Unreachable, 9 * REFUSAL_MS), Verdict::Keep);
    }

    #[test]
    fn staying_connected_settles() {
        let mut w = Watch::default();
        assert_eq!(w.observe(Cloud::Connected, 0), Verdict::Keep);
        assert_eq!(w.observe(Cloud::Connected, SETTLED_MS), Verdict::Settled);
        assert_eq!(w.observe(Cloud::Unreachable, SETTLED_MS + 1), Verdict::Keep);
        assert_eq!(w.observe(Cloud::Connected, SETTLED_MS + 2), Verdict::Keep);
        // A clock that goes back never underflows.
        let mut w = Watch::default();
        w.observe(Cloud::KeyRejected, 50_000);
        assert_eq!(w.observe(Cloud::KeyRejected, 10), Verdict::Keep);
    }
}
