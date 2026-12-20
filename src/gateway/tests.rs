use super::config::RouteMode;
use super::dispatch::{plain_target, SELECTION_TTL};
use super::managed::{check_control, ControlError};
use super::polling::{next_backoff, MAX_OFFLINE_BACKOFF, POLL_BACKOFF};
use std::time::Duration;

use super::*;

#[test]
fn plain_text_routing() {
    let now = SystemTime::now();
    let mut sel = None;
    assert_eq!(plain_target(&mut sel, None, now), None);
    assert_eq!(
        plain_target(&mut sel, Some("safe"), now).as_deref(),
        Some("safe")
    );
    sel = Some(("web".to_owned(), now));
    assert_eq!(
        plain_target(&mut sel, Some("safe"), now).as_deref(),
        Some("web")
    );
    assert_eq!(plain_target(&mut sel, None, now).as_deref(), Some("web"));
    // Expired selections clear and never fall back to anything but the default.
    let later = now + SELECTION_TTL + Duration::from_secs(1);
    assert_eq!(plain_target(&mut sel, None, later), None);
    assert!(sel.is_none());
    sel = Some(("web".to_owned(), now));
    assert_eq!(
        plain_target(&mut sel, Some("safe"), later).as_deref(),
        Some("safe")
    );
}

#[test]
fn selection_clears_at_expiry_or_after_clock_rollback() {
    let selected = SystemTime::now();
    for timestamp in [selected + SELECTION_TTL, selected - Duration::from_secs(1)] {
        let mut sel = Some(("desk".to_owned(), selected));
        assert_eq!(plain_target(&mut sel, None, timestamp), None);
        assert!(sel.is_none());
    }
}

#[test]
fn backoff_is_capped() {
    let mut b = POLL_BACKOFF;
    for _ in 0..20 {
        b = next_backoff(b);
    }
    assert_eq!(b, MAX_OFFLINE_BACKOFF);
    assert_eq!(
        next_backoff(Duration::from_secs(5)),
        Duration::from_secs(10)
    );
}

#[test]
fn control_guards() {
    let active = ActiveTurn {
        turn_id: "t1".into(),
        code: "K7Q2MX".into(),
    };
    assert_eq!(
        check_control(RouteMode::Managed, Some(&active), "k7q2mx"),
        Ok(&active)
    );
    assert_eq!(
        check_control(RouteMode::Managed, Some(&active), "K7Q2MY"),
        Err(ControlError::WrongCode)
    );
    assert_eq!(
        check_control(RouteMode::Managed, Some(&active), ""),
        Err(ControlError::WrongCode)
    );
    assert_eq!(
        check_control(RouteMode::Managed, None, "K7Q2MX"),
        Err(ControlError::NoActiveTurn)
    );
    assert_eq!(
        check_control(RouteMode::Existing, Some(&active), "K7Q2MX"),
        Err(ControlError::NotManaged)
    );
}
