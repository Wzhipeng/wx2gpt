//! Access that ends while the phone is looking: a grant expiring during a
//! slow listing, between pages, under an old menu, or after a task; and
//! saved access changing while a request waits for its last check.

use super::fakes::{Rig, SHOP_PROJECT};
use crate::gateway::copy::NotSent;
use crate::gateway::phone::{Listing, Older, Purpose, Snapshot, Stamp, Target, ThreadRef};
use crate::gateway::GrantRef;
use crate::platform::lock;

const CONTEXT: &str = "ctx";

fn thread(n: usize) -> ThreadRef {
    ThreadRef {
        project: "shop".into(),
        thread_id: format!("33333333-3333-4333-8333-{n:012}"),
        title: format!("退款{n}"),
    }
}

fn listing(count: usize) -> Snapshot {
    Snapshot {
        listing: Listing::Project {
            project: "shop".into(),
            threads: (0..count).map(thread).collect(),
            before: 0,
            older: Older::Nothing,
        },
        page: 0,
        page_size: 8,
    }
}

fn shop() -> GrantRef<'static> {
    GrantRef {
        results: false,
        alias: "shop",
        id: Some(SHOP_PROJECT),
        replies: true,
    }
}

#[test]
fn a_listing_that_finishes_after_expiry_shows_nothing() {
    let rig = Rig::with_project();
    let epoch = lock(&rig.gateway.phone).begin_load(Stamp::now());
    rig.access.expire("shop");
    rig.gateway
        .show_page(Purpose::Switch, listing(3), CONTEXT, Some(epoch));
    assert!(rig.last().starts_with("没有发送\n"), "{}", rig.last());
    assert!(!rig.sent().iter().any(|m| m.contains("退款")));
    assert!(lock(&rig.gateway.phone).seen_threads().is_empty());
}

#[test]
fn the_next_page_after_expiry_shows_no_titles_and_the_old_menu_is_gone() {
    let rig = Rig::with_project();
    lock(&rig.gateway.phone).remember_threads("shop", &(0..20).map(thread).collect::<Vec<_>>());
    rig.gateway
        .show_page(Purpose::Switch, listing(20), CONTEXT, None);
    assert!(rig.last().contains("退款0"), "{}", rig.last());
    rig.access.expire("shop");
    let mark = rig.mark();
    rig.send("下一页");
    let reply = rig.reply_after(mark);
    assert!(reply.starts_with("没有发送\n"), "{reply}");
    assert!(!reply.contains("退款"), "{reply}");
    rig.send("1");
    assert!(!rig.last().contains("退款"), "{}", rig.last());
    assert!(lock(&rig.gateway.phone).seen_threads().is_empty());
    assert_eq!(rig.tasks(), 0);
}

#[test]
fn old_tasks_hide_their_title_once_the_grant_ends() {
    let rig = Rig::with_project();
    rig.gateway.switch_to(Target::Thread(thread(7)), CONTEXT);
    let mark = rig.mark();
    rig.send("跑一下");
    rig.reply_after(mark);
    rig.send("任务");
    assert!(rig.last().contains("退款7"), "{}", rig.last());
    rig.access.expire("shop");
    rig.send("任务");
    assert!(!rig.last().contains("退款7"), "{}", rig.last());
    assert!(rig.last().contains("已结束的授权"), "{}", rig.last());
}

#[test]
fn the_last_write_check_sees_any_saved_change_and_a_saved_pause() {
    let rig = Rig::with_project();
    assert_eq!(rig.gateway.write_gate(shop()), Ok(()));
    rig.access.change_saved();
    assert_eq!(
        rig.gateway.write_gate(shop()),
        Err(NotSent::Revoked),
        "another grant was removed while this request waited"
    );
}

#[test]
fn a_pause_saved_elsewhere_blocks_the_last_write_check() {
    let rig = Rig::with_project();
    use crate::gateway::Access;
    rig.access.pause().unwrap();
    assert_eq!(rig.gateway.write_gate(shop()), Err(NotSent::Paused));
}

/// A status-only single grant waiting for review cannot be used, yet it
/// still keeps that chat's titles and answers narrowed under a project that
/// allows text. Listing titles and the reply policy of a project chat both
/// come from `thread_text_allowed`.
#[test]
fn a_status_only_grant_waiting_for_review_still_narrows_its_project() {
    let hidden = thread(7);
    let rig = Rig::with_project_status_only(&[&hidden.thread_id]);
    let p = rig.gateway.project("shop").unwrap().clone();
    assert!(!rig.gateway.thread_text_allowed(&p, &hidden.thread_id));
    assert!(rig.gateway.thread_text_allowed(&p, &thread(8).thread_id));
    // The phone is told it is the chat's own setting, not the project's.
    assert_eq!(
        rig.gateway.thread_status_only(&p, &hidden.thread_id),
        Some(crate::gateway::copy::StatusOnly::ChatInProject)
    );
    let mut narrow = p.clone();
    narrow.allow_text_reply = false;
    assert_eq!(
        rig.gateway
            .thread_status_only(&narrow, &thread(8).thread_id),
        Some(crate::gateway::copy::StatusOnly::Project)
    );

    rig.gateway.switch_to(Target::Thread(hidden), CONTEXT);
    assert!(rig.last().contains("此会话只回传状态。"), "{}", rig.last());
    rig.gateway.switch_to(Target::Thread(thread(8)), CONTEXT);
    assert!(!rig.last().contains("此会话只回传状态。"), "{}", rig.last());
}
