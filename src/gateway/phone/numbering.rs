//! Menu numbers. A number stays reserved for as long as the menu that
//! showed it could still be answered, so a late reply meant for an earlier
//! menu can never pick an item in a newer one. Each new menu takes the
//! lowest free numbers.

use std::time::Duration;

use super::Stamp;

/// Numbers are at most three digits.
pub(in crate::gateway) const MAX_NUMBER: usize = 999;

#[derive(Debug, Default)]
pub(in crate::gateway) struct Numbering {
    held: Vec<(usize, Stamp, Duration)>,
}

impl Numbering {
    /// `count` fresh numbers in ascending order, or `None` when too many
    /// are still reserved (the user is asked to wait and open a new menu).
    pub fn take(&mut self, count: usize, now: Stamp, ttl: Duration) -> Option<Vec<usize>> {
        self.held.retain(|(_, at, ttl)| at.fresh(*ttl, now));
        let free: Vec<usize> = (1..=MAX_NUMBER)
            .filter(|n| !self.held.iter().any(|(h, _, _)| h == n))
            .take(count)
            .collect();
        if free.len() < count {
            return None;
        }
        self.held.extend(free.iter().map(|n| (*n, now, ttl)));
        Some(free)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_menus_never_share_numbers() {
        let mut n = Numbering::default();
        let now = Stamp::now();
        let ttl = Duration::from_secs(300);
        assert_eq!(n.take(3, now, ttl), Some(vec![1, 2, 3]));
        assert_eq!(n.take(2, now, ttl), Some(vec![4, 5]));
        let later = now.shifted(Duration::from_secs(301), false);
        assert_eq!(n.take(2, later, ttl), Some(vec![1, 2]));
    }

    #[test]
    fn exhausted_numbers_ask_for_a_fresh_menu() {
        let mut n = Numbering::default();
        let now = Stamp::now();
        let ttl = Duration::from_secs(300);
        assert!(n.take(MAX_NUMBER, now, ttl).is_some());
        assert_eq!(n.take(1, now, ttl), None);
        assert_eq!(n.take(0, now, ttl), Some(vec![]));
    }
}
