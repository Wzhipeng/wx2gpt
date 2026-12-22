use super::views::{detail, list, summary};
use super::*;
use crate::gateway::copy::{NotSent, PhoneLanguage, Unknown};

const ZH: PhoneLanguage = PhoneLanguage::Chinese;

#[test]
fn states_follow_outcomes_and_never_change_after_the_end() {
    let mut book = TaskBook::new(1_000, Some(10));
    let day = Some(10);
    let a = book.begin("商城 · 支付异常".into(), None, Via::Selected, 1_000);
    book.set(a, State::Queued, 1_010, day);
    book.set(a, State::of(&Outcome::Answer("ok".into())), 1_020, day);
    book.set(a, State::Running, 1_030, day);
    assert_eq!(book.get(a).map(|t| t.state), Some(State::Succeeded));
    let b = book.begin("安全聊天".into(), None, Via::Once, 1_040);
    book.set(b, State::of(&Outcome::NotSent(NotSent::Busy)), 1_041, day);
    let c = book.begin("安全聊天".into(), None, Via::Command, 1_050);
    book.set(c, State::of(&Outcome::Unknown(Unknown::NoAck)), 1_051, day);
    let s = book.summary(day);
    assert_eq!(
        (s.counts.succeeded, s.counts.refused, s.counts.unknown),
        (1, 1, 1)
    );
    assert_eq!(s.active, 0);
    assert_eq!(s.started_today, Some(1_000));
}

#[test]
fn a_new_day_starts_new_counts_and_the_book_is_bounded() {
    let mut book = TaskBook::new(0, Some(1));
    let id = book.begin("x".into(), None, Via::Selected, 1);
    book.set(id, State::Succeeded, 2, Some(1));
    assert_eq!(book.summary(Some(1)).counts.succeeded, 1);
    let next = book.summary(Some(2));
    assert_eq!(next.counts, Counts::default());
    assert_eq!(next.started_today, None);
    for i in 0..(MAX_TASKS as u64 + 5) {
        book.begin(format!("t{i}"), None, Via::Selected, i);
    }
    assert_eq!(book.list().count(), MAX_TASKS);
}

#[test]
fn list_and_detail_carry_no_bodies() {
    let mut book = TaskBook::new(0, None);
    let a = book.begin("商城 · 支付异常".into(), None, Via::Selected, 0);
    book.set(a, State::Running, 0, None);
    let b = book.begin("数据平台 · 昨日报表".into(), None, Via::Once, 0);
    book.set(b, State::Queued, 0, None);
    let tasks: Vec<&Task> = book.list().collect();
    let numbered = vec![(1, tasks[1]), (2, tasks[0])];
    assert_eq!(
        list(ZH, &numbered),
        "任务\n\n1  商城 · 支付异常 · 任务 #1　处理中\n2  数据平台 · 昨日报表 · 任务 #2　Codex 已排队\n\n回复左侧序号看详情。发「取回 序号」查原回答。"
    );
    assert_eq!(list(ZH, &[]), "任务\n还没有任务记录。");
    book.set_control(
        a,
        Some(Control {
            alias: "safe".into(),
            code: "K7Q2".into(),
        }),
    );
    let text = detail(ZH, book.get(a).expect("task"));
    assert!(
        text.starts_with("商城 · 支付异常 · 任务 #1　处理中\n提交 "),
        "{text}"
    );
    assert!(
        text.ends_with("要调整：/steer safe K7Q2 内容\n要停止：/stop safe K7Q2"),
        "{text}"
    );
}

#[test]
fn summary_states_its_coverage() {
    let s = Summary {
        counts: Counts {
            succeeded: 3,
            unknown: 1,
            ..Counts::default()
        },
        active: 1,
        started_today: None,
    };
    assert_eq!(
        summary(ZH, &s),
        "今日\n完成 3 · 未知 1\n处理中 1\n\n发「任务」看列表。"
    );
    let started = Summary {
        started_today: Some(0),
        ..s
    };
    assert!(summary(ZH, &started).starts_with("今日（"));
    assert!(
        summary(PhoneLanguage::English, &started).starts_with("Today (since wx2gpt started at ")
    );
}
