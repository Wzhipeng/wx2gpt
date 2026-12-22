mod actions;
mod approvals;
mod expiry;
pub(super) mod fakes;
mod flows;
mod lists;

use super::config::RouteMode;
use super::polling::{next_backoff, MAX_OFFLINE_BACKOFF, POLL_BACKOFF};
use super::routes::{check_control, ControlError};
use std::time::Duration;

use super::*;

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
