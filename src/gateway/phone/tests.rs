use super::*;

const MIN: Duration = Duration::from_secs(60);
const IDLE: Duration = Duration::from_secs(15 * 60);
const MENU: Duration = Duration::from_secs(5 * 60);

fn thread(n: usize) -> ThreadRef {
    ThreadRef {
        project: "web".into(),
        thread_id: format!("id-{n}"),
        title: format!("t{n}"),
    }
}

fn pick(s: &mut PhoneState, n: usize, now: Stamp) {
    s.select(Target::Thread(thread(n)), format!("id-{n}"), now, IDLE);
}

fn at(now: Stamp, minutes: u64) -> Stamp {
    now.shifted(MIN * minutes as u32, false)
}

#[test]
fn reserved_words_are_exact_whole_messages() {
    assert_eq!(word(" 菜单 "), Some(Word::Menu));
    assert_eq!(word("MENU"), Some(Word::Menu));
    assert_eq!(word("3"), Some(Word::Number(3)));
    assert_eq!(word("３"), Some(Word::Number(3)));
    assert_eq!(word("1234"), None);
    assert_eq!(word("菜单 一下"), None);
    assert_eq!(word("3 apples"), None);
    assert_eq!(word("新建"), Some(Word::New));
    assert_eq!(word("确认"), Some(Word::Confirm));
    assert_eq!(word("hello"), None);
}

#[test]
fn choices_need_a_delivered_fresh_menu() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
    let epoch = s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now, MENU);
    // Not yet acknowledged by WeChat.
    assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
    let epoch2 = s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now, MENU);
    s.mark_delivered(epoch);
    assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu), "stale epoch");
    s.offer_menu(vec![(1, Item::Route("safe".into()))], None, now, MENU);
    s.mark_delivered(epoch2 + 1);
    assert_eq!(s.choose(2, now), Err(ChoiceError::NotListed));
    assert_eq!(s.choose(1, now), Ok(Item::Route("safe".into())));
    // Consumed: a repeated number fails closed.
    assert_eq!(s.choose(1, now), Err(ChoiceError::NoMenu));
}

#[test]
fn menus_expire_with_their_own_timeout_and_clock_rollback() {
    let now = Stamp::now();
    for (ttl, later, ok) in [
        (MENU, now.shifted(MENU, false), false),
        (
            MENU,
            now.shifted(MENU - Duration::from_secs(1), false),
            true,
        ),
        (MENU, now.shifted(Duration::from_secs(1), true), false),
        (MIN, at(now, 1), false),
        (15 * MIN, at(now, 14), true),
    ] {
        let mut s = PhoneState::default();
        let e = s.offer_menu(vec![(1, Item::Dot)], None, now, ttl);
        s.mark_delivered(e);
        assert_eq!(s.choose(1, later).is_ok(), ok, "{ttl:?}");
    }
}

#[test]
fn paging_keeps_the_snapshot_size_and_numbers() {
    let list = ProjectList {
        project: "web".into(),
        threads: (0..10).map(thread).collect(),
        page: 0,
        page_size: 8,
    };
    assert_eq!(list.pages(), 2);
    let first = list.page_items();
    assert_eq!(first.len(), 8);
    assert_eq!(first[0], (1, Item::Thread(thread(0))));
    let second = ProjectList {
        page: 1,
        ..list.clone()
    }
    .page_items();
    assert_eq!(
        second,
        vec![(9, Item::Thread(thread(8))), (10, Item::Thread(thread(9)))]
    );
    let small = ProjectList {
        page_size: 3,
        page: 3,
        ..list
    };
    assert_eq!(small.pages(), 4);
    assert_eq!(small.page_items(), vec![(10, Item::Thread(thread(9)))]);
    let now = Stamp::now();
    let mut s = PhoneState::default();
    let e = s.offer_menu(second, None, now, MENU);
    s.mark_delivered(e);
    // A late reply for page one does not select from page two.
    assert_eq!(s.choose(3, now), Err(ChoiceError::NotListed));
}

#[test]
fn forms_use_the_menu_timeout_and_confirm_at_most_5_minutes() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    let long = Timing {
        menu_minutes: 15,
        ..Timing::default()
    };
    // Arming a prompt disarms the previous write destination.
    let e = s.offer_form(Form::FirstPrompt("web".into()), now, &long);
    assert!(s.selection.is_none());
    s.mark_delivered(e);
    assert_eq!(
        s.take_form(at(now, 14)),
        FormInput::Ready(Form::FirstPrompt("web".into()))
    );
    let e = s.offer_form(Form::ConfirmRename(thread(1), "x".into()), now, &long);
    s.mark_delivered(e);
    assert_eq!(s.take_form(at(now, 5)), FormInput::Stale);
    assert_eq!(s.take_form(now), FormInput::None);
    // An unacknowledged prompt swallows the text instead of forwarding it.
    s.offer_form(Form::Dot, now, &Timing::default());
    assert_eq!(s.take_form(now), FormInput::Stale);
    let e = s.offer_form(Form::Dot, now, &Timing::default());
    s.mark_delivered(e);
    assert_eq!(s.take_form(at(now, 5)), FormInput::Stale);
}

#[test]
fn loads_install_only_if_nothing_changed() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    let e = s.begin_load();
    assert!(s.loading && s.selection.is_none());
    s.reset();
    assert!(s.offer_menu_if(e, vec![], None, now, MENU).is_none());
    assert!(!s.end_load(e));
    let e = s.begin_load();
    assert!(s.end_load(e));
    assert!(s.offer_menu_if(e, vec![], None, now, MENU).is_some());
    assert!(!s.loading);
}

fn ended(s: &mut PhoneState, now: Stamp) -> bool {
    matches!(s.plain(None, now), Plain::Expired(_))
}

#[test]
fn idle_selection_expires_exactly_and_is_reported_once() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    assert_eq!(
        s.plain(Some("safe"), now),
        Plain::Target(Target::Route("safe".into()))
    );
    pick(&mut s, 1, now);
    assert_eq!(s.idle(at(now, 1)), Some(Idle::Minutes(14, 15)));
    let just_before = now.shifted(IDLE - Duration::from_secs(1), false);
    assert_eq!(
        s.plain(Some("safe"), just_before),
        Plain::Target(Target::Thread(thread(1)))
    );
    match s.plain(Some("safe"), now.shifted(IDLE, false)) {
        Plain::Expired(e) => {
            assert_eq!(e.target, Target::Thread(thread(1)));
            assert_eq!(e.key, "id-1");
            assert_eq!(e.ttl, IDLE);
            assert_eq!(e.deadline, now.unix_secs().map(|n| n + 15 * 60));
        }
        other => panic!("{other:?}"),
    }
    assert!(s.selection.is_none());
    assert_eq!(
        s.plain(Some("safe"), at(now, 16)),
        Plain::Target(Target::Route("safe".into()))
    );
    // Clock rollback ends a selection, even while working.
    pick(&mut s, 1, now);
    s.begin_work("id-1", now);
    let back = now.shifted(Duration::from_secs(5), true);
    assert!(ended(&mut s, back));
}

#[test]
fn expiry_is_final_once_seen() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    // Status only looked at it, after the deadline.
    assert_eq!(s.idle(at(now, 15)), Some(Idle::Ended));
    assert_eq!(s.selection(at(now, 15)), None);
    // A one-off /ask to the same conversation does not revive it.
    s.begin_work("id-1", at(now, 16));
    assert_eq!(s.selection(at(now, 17)), None);
    s.end_work("id-1", at(now, 18), IDLE, true);
    assert_eq!(s.idle(at(now, 19)), Some(Idle::Ended));
    assert!(
        ended(&mut s, at(now, 19)),
        "the first stale text is refused"
    );
    // Same, when the one-off /ask arrives before anything looked at it.
    pick(&mut s, 1, now);
    s.begin_work("id-1", at(now, 20));
    s.end_work("id-1", at(now, 21), IDLE, true);
    assert!(ended(&mut s, at(now, 22)));
    // A rollback, even once the clock is back, stays final.
    pick(&mut s, 1, now);
    let back = now.shifted(Duration::from_secs(5), true);
    assert_eq!(s.selection(back), None);
    s.begin_work("id-1", at(now, 1));
    s.end_work("id-1", at(now, 2), IDLE, true);
    assert_eq!(s.selection(at(now, 3)), None);
}

#[test]
fn rollback_forbids_any_later_resume() {
    let now = Stamp::now();
    let back = now.shifted(Duration::from_secs(5), true);
    // Seen by status during the rollback, consumed after the clock caught up.
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    assert_eq!(s.idle(back), Some(Idle::Ended));
    match s.plain(Some("safe"), at(now, 20)) {
        Plain::Expired(e) => assert_eq!(e.deadline, None, "no desktop resume"),
        other => panic!("{other:?}"),
    }
    // Seen first by a one-off /ask during the rollback.
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", back);
    s.end_work("id-1", at(now, 1), IDLE, true);
    match s.plain(None, at(now, 2)) {
        Plain::Expired(e) => assert_eq!(e.deadline, None),
        other => panic!("{other:?}"),
    }
    // A normal idle expiry keeps its deadline for the overlap check.
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    match s.plain(None, at(now, 15)) {
        Plain::Expired(e) => assert!(e.deadline.is_some()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn ask_after_an_ended_selection_never_unlocks_it() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    assert_eq!(s.idle(at(now, 16)), Some(Idle::Ended));
    // /ask A twice, both accepted and finished, overlapping work.
    s.begin_work("id-1", at(now, 17));
    s.begin_work("id-1", at(now, 18));
    assert_eq!(s.selection(at(now, 18)), None);
    assert_eq!(s.idle(at(now, 18)), Some(Idle::Ended));
    s.end_work("id-1", at(now, 19), IDLE, true);
    s.end_work("id-1", at(now, 20), IDLE, true);
    assert!(matches!(
        s.plain(Some("safe"), at(now, 21)),
        Plain::Expired(_)
    ));
    assert_eq!(
        s.plain(Some("safe"), at(now, 21)),
        Plain::Target(Target::Route("safe".into()))
    );
}

#[test]
fn status_reports_the_saved_limit() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    s.select(Target::Thread(thread(1)), "id-1".into(), now, 60 * MIN);
    assert_eq!(s.idle(at(now, 10)), Some(Idle::Minutes(50, 60)));
}

#[test]
fn exact_boundary() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    assert!(s
        .selection(now.shifted(IDLE - Duration::from_millis(1), false))
        .is_some());
    assert!(s.selection(now.shifted(IDLE, false)).is_none());
}

#[test]
fn running_work_is_not_idle_40_plus_15_is_55() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", now);
    assert_eq!(s.idle(at(now, 40)), Some(Idle::Working));
    assert_eq!(
        s.plain(None, at(now, 40)),
        Plain::Target(Target::Thread(thread(1)))
    );
    s.end_work("id-1", at(now, 40), IDLE, true);
    assert_eq!(s.idle(at(now, 41)), Some(Idle::Minutes(14, 15)));
    assert!(s.selection(at(now, 54)).is_some());
    assert!(ended(&mut s, at(now, 55)));
}

#[test]
fn queue_delay_failures_and_refusals() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    // Accepted at minute 10, queued for 30 minutes, failed at 40.
    s.begin_work("id-1", at(now, 10));
    assert!(s.selection(at(now, 39)).is_some());
    s.end_work("id-1", at(now, 40), IDLE, true);
    assert!(s.selection(at(now, 54)).is_some());
    assert!(s.selection(at(now, 55)).is_none());
    // Lost acknowledgment counts as a final state of an accepted send.
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", at(now, 3));
    s.end_work("id-1", at(now, 3), IDLE, true);
    assert!(s.selection(at(now, 17)).is_some());
    assert!(s.selection(at(now, 18)).is_none());
    // A refused send (busy, verification failed) does not extend.
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", at(now, 10));
    s.end_work("id-1", at(now, 10), IDLE, false);
    assert!(s.selection(at(now, 15)).is_none());
}

#[test]
fn other_targets_do_not_extend_the_selection() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-2", at(now, 1));
    s.begin_work("route:safe", at(now, 2));
    assert_eq!(s.idle(at(now, 10)), Some(Idle::Minutes(5, 15)));
    s.end_work("id-2", at(now, 14), IDLE, true);
    assert!(s.selection(at(now, 15)).is_none());
    // An individual alias and a project entry for the same thread share the key.
    s.select(Target::Route("web".into()), "id-1".into(), now, IDLE);
    s.begin_work("id-1", at(now, 1));
    assert_eq!(s.idle(at(now, 30)), Some(Idle::Working));
    s.end_work("id-1", at(now, 30), IDLE, true);
    assert_eq!(
        s.plain(None, at(now, 44)),
        Plain::Target(Target::Route("web".into()))
    );
}

#[test]
fn delayed_result_after_leave_or_switch_never_resurrects() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", now);
    // /leave, then a late completion.
    s.reset();
    s.end_work("id-1", at(now, 30), IDLE, true);
    assert!(s.selection.is_none());
    // Switch to thread 2; thread 1 finishes later.
    pick(&mut s, 1, now);
    s.begin_work("id-1", now);
    s.reset();
    pick(&mut s, 2, at(now, 5));
    s.end_work("id-1", at(now, 19), IDLE, true);
    assert!(
        s.selection(at(now, 20)).is_none(),
        "thread 2 idled out at 20"
    );
    // Reselecting the same thread while its work runs counts as working.
    pick(&mut s, 1, at(now, 31));
    s.begin_work("id-1", at(now, 31));
    s.reset();
    pick(&mut s, 1, at(now, 32));
    assert_eq!(s.idle(at(now, 60)), Some(Idle::Working));
    s.end_work("id-1", at(now, 60), IDLE, true);
    assert_eq!(s.idle(at(now, 61)), Some(Idle::Minutes(14, 15)));
}

#[test]
fn a_new_idle_preference_applies_at_the_next_result() {
    let now = Stamp::now();
    let mut s = PhoneState::default();
    pick(&mut s, 1, now);
    s.begin_work("id-1", at(now, 1));
    s.end_work("id-1", at(now, 2), 60 * MIN, true);
    assert!(s.selection(at(now, 61)).is_some());
    assert!(s.selection(at(now, 62)).is_none());
}
