//! Long project listings: windows of about 200 conversations, "next" on
//! the last page of a window, the 2000 cap, and one settings read per list.

use super::fakes::Rig;
use crate::gateway::phone::{
    Listing, Older, Purpose, Snapshot, ThreadRef, MAX_LISTED, MAX_SNAPSHOT,
};
use crate::platform::lock;

fn threads(count: usize) -> Vec<ThreadRef> {
    (0..count)
        .map(|n| ThreadRef {
            project: "shop".into(),
            thread_id: format!("33333333-3333-4333-8333-{n:012}"),
            title: format!("退款{n}"),
        })
        .collect()
}

fn window(count: usize, before: usize, older: Older, page: usize) -> Snapshot {
    Snapshot {
        listing: Listing::Project {
            project: "shop".into(),
            threads: threads(count).into(),
            before,
            older,
        },
        page,
        page_size: 8,
    }
}

fn last_page(count: usize) -> usize {
    count.div_ceil(8) - 1
}

#[test]
fn the_last_page_of_a_window_offers_the_next_one() {
    let rig = Rig::with_project();
    let more = || Older::Load("cursor-2".into());
    rig.gateway.show_page(
        Purpose::Switch,
        window(MAX_SNAPSHOT, 0, more(), last_page(MAX_SNAPSHOT)),
        "ctx",
        None,
    );
    let text = rig.last();
    assert!(text.contains("继续加载"), "{text}");
    assert!(text.contains("「下一页」"), "{text}");
    let snapshot = window(MAX_SNAPSHOT, 0, more(), last_page(MAX_SNAPSHOT));
    assert_eq!(snapshot.next_window(), Some(("cursor-2", MAX_SNAPSHOT)));
    assert_eq!(window(MAX_SNAPSHOT, 0, more(), 0).next_window(), None);

    // A later window says which conversations it holds.
    rig.gateway.show_page(
        Purpose::Switch,
        window(50, 200, Older::Nothing, 0),
        "ctx",
        None,
    );
    assert!(rig.last().contains("第 201–250 个会话"), "{}", rig.last());
    assert!(!rig.last().contains("继续加载"), "{}", rig.last());
}

#[test]
fn the_listing_stops_at_its_cap_and_points_to_search() {
    let rig = Rig::with_project();
    rig.gateway.show_page(
        Purpose::Switch,
        window(200, MAX_LISTED - 200, Older::Capped, last_page(200)),
        "ctx",
        None,
    );
    let text = rig.last();
    assert!(text.contains("最多列出 2000 个会话"), "{text}");
    assert!(text.contains("「切到 名称」"), "{text}");
    assert!(!text.contains("「下一页」"), "{text}");
}

/// Building a list reads the saved access once, however many entries it
/// has (it used to read desktop.json once per entry).
#[test]
fn a_list_reads_the_saved_access_once() {
    let rig = Rig::with_project();
    lock(&rig.gateway.phone).remember_threads("shop", &threads(MAX_SNAPSHOT));
    let before = rig.access.reads();
    let entries = rig.gateway.catalog();
    assert!(entries.len() > MAX_SNAPSHOT, "{}", entries.len());
    assert_eq!(rig.access.reads() - before, 1);
}
