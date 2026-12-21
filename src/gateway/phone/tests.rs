//! Navigation state on its own: what a message may do, given what the
//! phone was shown, when, and in which received batch.

use std::time::Duration;

use super::state::{HOLD_MAX_CHARS, HOLD_WINDOW};
use super::*;
use crate::gateway::intake::{Arrival, Boundary};

const MENU: Duration = Duration::from_secs(300);
const IDLE: Duration = Duration::from_secs(600);
const REV: u64 = 7;
const SENT_MS: u64 = 1_800_000_000_123;

fn route(alias: &str) -> Target {
    Target::Route(alias.to_owned())
}

fn thread(title: &str) -> Target {
    Target::Thread(ThreadRef {
        project: "shop".into(),
        thread_id: format!("id-{title}"),
        title: title.into(),
    })
}

fn topic() -> Target {
    Target::Topic(Topic {
        id: 1,
        day: 20_000,
        at: 0,
        title: "日报".into(),
        text: "昨日指标正常".into(),
    })
}

/// Confirmed after batch 1 was received, at `SENT_MS`.
fn armed() -> Boundary {
    Boundary::at(1, SENT_MS)
}

/// Written after the send, in a later batch.
fn later() -> Arrival {
    Arrival {
        batch: 2,
        created_ms: SENT_MS + 4_321,
    }
}

/// In the batch that was already received when the send was confirmed.
fn same_batch() -> Arrival {
    Arrival {
        batch: 1,
        created_ms: SENT_MS + 50,
    }
}

fn selected(state: &mut PhoneState, target: Target, since: Stamp) {
    let key = format!("{target:?}");
    state.activate(target, key, armed(), since, IDLE);
}

fn switch_menu(state: &mut PhoneState, now: Stamp, items: Vec<Item>) -> Vec<(usize, Item)> {
    state.pause(Why::Switching, now);
    let (epoch, items) = state
        .offer_menu(Purpose::Switch, items, None, (now, MENU, REV))
        .expect("numbers");
    assert!(state.arm(epoch, armed()));
    items
}

#[test]
fn plain_text_goes_only_to_a_confirmed_destination_from_a_later_batch() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    assert_eq!(state.plain(later(), now), Plain::Default);
    selected(&mut state, route("web"), now);
    assert_eq!(state.plain(later(), now), Plain::Target(route("web")));
    assert_eq!(state.plain(same_batch(), now), Plain::Early);
    let early = Arrival {
        batch: 2,
        created_ms: SENT_MS - 430,
    };
    assert_eq!(state.plain(early, now), Plain::Early);
}

#[test]
fn a_switch_menu_holds_back_text_until_a_choice_is_confirmed() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now);
    let items = switch_menu(
        &mut state,
        now,
        vec![Item::Target(route("safe")), Item::Target(route("web"))],
    );
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Switching));
    assert_eq!(state.input(later(), now, REV), Input::Choosing);
    // A number in the batch that opened the menu is too early, and keeps the menu.
    assert_eq!(
        state.choose(items[0].0, same_batch(), now, REV),
        Err(ChoiceError::Early)
    );
    let (purpose, item) = state.choose(items[0].0, later(), now, REV).expect("choice");
    assert_eq!(
        (purpose, item),
        (Purpose::Switch, Item::Target(route("safe")))
    );
    // Consumed: forwarding stays paused until the selection notice is confirmed.
    assert_eq!(state.waits(), None);
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Switching));
}

#[test]
fn unconfirmed_expired_or_outdated_menus_never_act() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    state.pause(Why::Switching, now);
    let (_, items) = state
        .offer_menu(
            Purpose::Switch,
            vec![Item::Target(route("safe"))],
            None,
            (now, MENU, REV),
        )
        .expect("numbers");
    let n = items[0].0;
    assert_eq!(
        state.choose(n, later(), now, REV),
        Err(ChoiceError::Unconfirmed)
    );
    assert_eq!(state.choose(n, later(), now, REV), Err(ChoiceError::NoMenu));

    let items = switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    let late = now.shifted(MENU + Duration::from_secs(1), false);
    assert_eq!(
        state.choose(items[0].0, later(), late, REV),
        Err(ChoiceError::Expired)
    );

    let items = switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    assert_eq!(
        state.choose(items[0].0, later(), now, REV + 1),
        Err(ChoiceError::Outdated)
    );

    switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    assert_eq!(state.input(later(), now, REV + 1), Input::Stale);
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Switching));
}

#[test]
fn numbers_are_never_reused_while_an_earlier_menu_may_be_on_screen() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    let first = switch_menu(
        &mut state,
        now,
        vec![Item::Target(route("a")), Item::Target(route("b"))],
    );
    let second = switch_menu(&mut state, now, vec![Item::Target(route("c"))]);
    assert!(first.iter().all(|(n, _)| *n != second[0].0));
    // A number from the first menu does not pick from the second.
    assert_eq!(
        state.choose(first[0].0, later(), now, REV),
        Err(ChoiceError::NotListed)
    );
}

#[test]
fn read_only_lists_never_hold_back_text() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    let (epoch, items) = state
        .offer_menu(
            Purpose::Tasks,
            vec![Item::Task(1), Item::Task(2)],
            None,
            (now, MENU, REV),
        )
        .expect("numbers");
    state.arm(epoch, armed());
    assert_eq!(
        state.choose(items[1].0, later(), now, REV),
        Ok((Purpose::Tasks, Item::Task(2)))
    );
    assert_eq!(
        state.waits(),
        Some(Waits::List),
        "a list stays for more numbers"
    );
    assert_eq!(state.input(later(), now, REV), Input::None);
    assert_eq!(state.plain(later(), now), Plain::Default);
}

#[test]
fn forms_take_one_message_written_after_them() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    let epoch = state.offer_form(Form::Once(route("safe")), (now, MENU, REV));
    assert_eq!(state.form(later(), now, REV), None, "not armed yet");
    state.arm(epoch, armed());
    assert_eq!(state.input(same_batch(), now, REV), Input::Early);
    assert_eq!(state.form(later(), now, REV + 1), None, "access changed");
    assert_eq!(
        state.input(later(), now, REV),
        Input::Form(Form::Once(route("safe")))
    );
    assert_eq!(state.input(later(), now, REV), Input::None, "used once");
}

#[test]
fn cancel_returns_to_a_selection_with_its_original_timer() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now.ago(500));
    switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    let Some(Resume::Selection(_)) = state.resume(now) else {
        panic!("selection kept for cancel");
    };
    let resume = state.resume(now).expect("paused");
    state.restore(resume, armed(), now);
    assert_eq!(
        state.idle(now),
        Some(Idle::Minutes(2, 10)),
        "100 s left, not a new 10 min"
    );
    // After the remaining time, cancel has nothing to return to.
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now.ago(500));
    switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    let later_on = now.shifted(Duration::from_secs(200), false);
    assert!(matches!(state.resume(later_on), Some(Resume::Nothing)));
}

#[test]
fn restoring_an_expired_selection_ends_it_instead() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now.ago(500));
    switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    let resume = state.resume(now).expect("paused");
    let later_on = now.shifted(Duration::from_secs(200), false);
    state.restore(resume, armed(), later_on);
    assert!(matches!(state.plain(later(), later_on), Plain::Ended(_)));
}

#[test]
fn accepted_work_refreshes_only_its_own_conversation() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now.ago(500));
    let key = format!("{:?}", route("web"));
    state.begin_work(&key, now);
    switch_menu(&mut state, now, vec![Item::Target(route("safe"))]);
    state.end_work(&key, now, IDLE, true);
    let resume = state.resume(now).expect("paused");
    state.restore(resume, armed(), now);
    assert_eq!(state.idle(now), Some(Idle::Minutes(10, 10)));
    state.begin_work("other", now);
    state.end_work(
        "other",
        now.shifted(Duration::from_secs(120), false),
        IDLE,
        true,
    );
    assert_eq!(
        state.idle(now.shifted(Duration::from_secs(120), false)),
        Some(Idle::Minutes(8, 10))
    );
}

#[test]
fn an_idle_selection_ends_once_and_becomes_previous() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("web"), now.ago(700));
    let Plain::Ended(ended) = state.plain(later(), now) else {
        panic!("ended");
    };
    assert_eq!(ended.target, route("web"));
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Ended));
    assert_eq!(state.previous(), Some(route("web")));
}

#[test]
fn a_clock_rollback_forgets_what_could_be_resumed_or_chosen() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, route("a"), now);
    selected(&mut state, route("b"), now);
    assert_eq!(state.previous(), Some(route("a")));
    state.note_late(route("a"), armed(), now);
    state.offer_form(Form::Once(route("a")), (now, MENU, REV));
    state.observe_clock(now);
    state.observe_clock(now.shifted(Duration::from_secs(3_600), true));
    assert_eq!(state.previous(), None);
    assert_eq!(state.waits(), None);
    assert_eq!(state.take_hold("继续", later(), now), None);
    // The selection is never offered back and does not become previous.
    let back = now.shifted(Duration::from_secs(3_600), true);
    assert!(matches!(state.plain(later(), back), Plain::Ended(_)));
    assert_eq!(state.previous(), None);
}

#[test]
fn a_short_message_right_after_a_late_result_is_held_for_a_choice() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    state.note_late(route("a"), armed(), now);
    assert_eq!(state.take_hold("继续", later(), now), Some(route("a")));
    assert_eq!(
        state.take_hold("继续", later(), now),
        None,
        "one hold per result"
    );
    state.note_late(route("a"), armed(), now);
    let long = "好".repeat(HOLD_MAX_CHARS + 1);
    assert_eq!(state.take_hold(&long, later(), now), None);
    state.note_late(route("a"), armed(), now.ago(HOLD_WINDOW.as_secs() + 1));
    assert_eq!(state.take_hold("继续", later(), now), None);
    state.note_late(route("a"), armed(), now);
    assert_eq!(state.take_hold("继续", same_batch(), now), None);
}

#[test]
fn losing_dot_drops_every_copy_of_an_excerpt() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    selected(&mut state, topic(), now);
    selected(&mut state, route("web"), now);
    assert_eq!(state.previous(), Some(topic()));
    state.note_late(topic(), armed(), now);
    state.offer_form(
        Form::Preview(match topic() {
            Target::Topic(t) => t,
            _ => unreachable!(),
        }),
        (now, MENU, REV),
    );
    state.drop_topics(now);
    assert_eq!(state.previous(), None);
    assert_eq!(state.waits(), None);
    assert_eq!(state.take_hold("继续", later(), now), None);
    assert_eq!(
        state.plain(later(), now),
        Plain::Target(route("web")),
        "other selections stay"
    );
    selected(&mut state, topic(), now);
    state.drop_topics(now);
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Revoked));
    assert!(matches!(state.resume(now), Some(Resume::Nothing)));
}

#[test]
fn recents_keep_three_without_topics_and_forget_revoked_targets() {
    let now = Stamp::now();
    let mut state = PhoneState::default();
    for t in [route("a"), thread("支付"), route("b"), topic(), route("c")] {
        selected(&mut state, t, now);
    }
    assert_eq!(state.recents(), &[route("c"), route("b"), thread("支付")]);
    state.forget(&route("c"), now);
    assert_eq!(state.recents(), &[route("b"), thread("支付")]);
    assert_eq!(state.plain(later(), now), Plain::Paused(Why::Revoked));
    state.retitle("id-支付", "退款");
    let Target::Thread(renamed) = &state.recents()[1] else {
        panic!("thread");
    };
    assert_eq!(
        (renamed.thread_id.as_str(), renamed.title.as_str()),
        ("id-支付", "退款")
    );
}
