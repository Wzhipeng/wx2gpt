//! Whole conversations through `dispatch`, against fakes. Each test reads
//! like the phone screen: what was sent, and what came back.

use super::fakes::{Rig, INTERNAL_DEFAULT};
use crate::gateway::copy::{Outcome, StatusOnly};
use crate::gateway::phone::Target;
use crate::gateway::PhoneLanguage;
use crate::platform;
use crate::wechat::Delivery;

fn web() -> Target {
    Target::Route("web".into())
}

fn safe() -> Target {
    Target::Route("safe".into())
}

/// Switches to 支付 the normal way: menu, then a number in a later batch.
fn select_web(rig: &Rig) {
    rig.send("切换");
    let n = rig.number_of("支付");
    rig.send(&n);
    assert_eq!(
        rig.last(),
        "支付\n已切换，可直接提问。\n记录在 Mac 的 Codex 原会话里。发「切换」换会话。\n\n沿用原会话权限，可能修改文件。"
    );
}

#[test]
fn choose_by_number_then_plain_text_goes_there() {
    let rig = Rig::new();
    rig.send("切换。");
    assert!(
        rig.last()
            .starts_with("切换会话\n选好之前，消息不会转发。\n\n"),
        "{}",
        rig.last()
    );
    assert!(rig.last().ends_with("\n\n回复编号选择，或发「取消」。"));
    let n = rig.number_of("支付");
    rig.send(&n);
    let mark = rig.mark();
    rig.send("支付测试跑一下");
    assert_eq!(
        rig.reply_after(mark),
        "支付 · 任务 #1　已完成\n\n支付测试全部通过。"
    );
    assert_eq!(rig.codex.jobs(), vec![(web(), "支付测试跑一下".to_owned())]);
}

#[test]
fn a_number_and_text_in_one_batch_never_act_together() {
    let rig = Rig::new();
    rig.send("切换");
    let n = rig.number_of("支付");
    rig.batch(&[&n, "跑一下测试"]);
    assert_eq!(
        rig.tasks(),
        0,
        "the text was written before the switch was confirmed"
    );
    assert!(rig.last().starts_with("没有发送\n"), "{}", rig.last());
    let mark = rig.mark();
    rig.send("跑一下测试");
    rig.reply_after(mark);
    assert_eq!(rig.codex.jobs(), vec![(web(), "跑一下测试".to_owned())]);
}

#[test]
fn text_during_a_switch_is_never_sent_anywhere() {
    let rig = Rig::new();
    select_web(&rig);
    rig.send("切换");
    rig.send("这条不该发出去");
    rig.send("原文：这条也不该");
    assert_eq!(rig.tasks(), 0);
    assert!(rig.last().starts_with("没有发送\n"), "{}", rig.last());
    // Cancel returns to 支付, and text flows again.
    rig.send("取消");
    let mark = rig.mark();
    rig.send("现在可以了");
    rig.reply_after(mark);
    assert_eq!(rig.codex.jobs(), vec![(web(), "现在可以了".to_owned())]);
}

#[test]
fn an_unconfirmed_switch_leaves_forwarding_paused() {
    let rig = Rig::new();
    rig.send("切换");
    let n = rig.number_of("支付");
    rig.deliveries(Delivery::Uncertain);
    rig.send(&n);
    rig.deliveries(Delivery::Confirmed);
    rig.send("你好");
    assert_eq!(rig.tasks(), 0);
    assert!(rig.last().starts_with("没有发送\n"), "{}", rig.last());
}

#[test]
fn ask_once_sends_exactly_one_message_then_returns() {
    let rig = Rig::new();
    rig.send("只问");
    let n = rig.number_of("支付");
    rig.send(&n);
    assert_eq!(
        rig.last(),
        "仅下一条 · 支付\n之后回到「安全聊天」。\n\n沿用原会话权限，可能修改文件。"
    );
    let mark = rig.mark();
    rig.send("一次性的问题");
    assert_eq!(
        rig.reply_after(mark),
        "支付 · 任务 #1　已完成\n\n支付测试全部通过。\n\n下一条消息将发往「安全聊天」。"
    );
    let mark = rig.mark();
    rig.send("继续");
    rig.reply_after(mark);
    assert_eq!(
        rig.codex.jobs(),
        vec![
            (web(), "一次性的问题".to_owned()),
            (safe(), "继续".to_owned())
        ]
    );
}

#[test]
fn an_expired_grant_gets_no_result_and_no_new_request() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    let mark = rig.mark();
    rig.send("长任务");
    rig.codex.wait_for_jobs(1);
    rig.access.expire("web");
    rig.codex.release();
    assert_eq!(
        rig.reply_after(mark),
        "结果没有发回\n授权已失效，请在 Mac 上重新授权。"
    );
    rig.send("再来一条");
    assert_eq!(rig.codex.jobs().len(), 1);
    // The ended grant is forgotten before the next message is read, so the
    // reply offers a way out instead of pointing back at it.
    assert_eq!(
        rig.last(),
        "没有发送\n授权已失效，转发已暂停。\n\n发「切换」重选，或发「退出」回到「安全聊天」。"
    );
}

#[test]
fn any_saved_access_change_stops_every_send_until_reconnect() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    rig.send("查一下");
    rig.codex.wait_for_jobs(1);
    let mark = rig.mark();
    rig.access.change_saved();
    rig.codex.release();
    std::thread::sleep(std::time::Duration::from_millis(100));
    for word in ["状态", "任务", "切换", "检查", "你好"] {
        rig.send(word);
    }
    rig.gateway.deliver_dot_reply("ctx", "Dot 回复");
    assert_eq!(rig.mark(), mark, "{:#?}", rig.sent());
    assert!(rig.stale());
    assert_eq!(rig.codex.jobs().len(), 1);
}

#[test]
fn a_changed_binding_hears_nothing_back() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    rig.send("查一下");
    rig.codex.wait_for_jobs(1);
    let mark = rig.mark();
    rig.access.rebind();
    rig.codex.release();
    std::thread::sleep(std::time::Duration::from_millis(100));
    rig.send("状态");
    assert_eq!(rig.mark(), mark);
}

#[test]
fn pause_stops_forwarding_and_holds_back_answers_until_the_mac_resumes() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    rig.send("长任务");
    rig.codex.wait_for_jobs(1);
    rig.send("暂停");
    assert!(rig.gateway.dispatch_paused());
    rig.send("暂停之后");
    assert_eq!(rig.last(), "支付　没有发送\n转发已暂停，请在 Mac 上恢复。");
    let mark = rig.mark();
    rig.codex.release();
    let result = rig.reply_after(mark);
    assert!(result.starts_with("支付 · 任务 #1　已完成\n"), "{result}");
    assert!(!result.contains("支付测试全部通过"), "{result}");
    assert_eq!(
        rig.codex.jobs().len(),
        1,
        "the running task kept running; nothing new started"
    );
    rig.gateway.resume_dispatch();
    assert!(
        rig.gateway.dispatch_paused(),
        "a resume before the Mac saved one is ignored"
    );
    rig.access.resume_saved();
    rig.gateway.resume_dispatch();
    assert!(!rig.gateway.dispatch_paused());
}

#[test]
fn a_pause_is_saved_before_the_phone_hears_it_worked() {
    let rig = Rig::new();
    rig.send("暂停");
    assert!(rig.access.saved_pause(), "saved, so a restart stays paused");
    assert!(rig.last().starts_with("已暂停全部转发\n"), "{}", rig.last());
}

#[test]
fn a_pause_that_cannot_be_saved_still_holds_and_says_so() {
    let rig = Rig::new();
    rig.access.fail_saving();
    rig.send("暂停");
    assert!(rig.gateway.dispatch_paused(), "held in memory at once");
    assert!(!rig.access.saved_pause());
    assert!(
        rig.last().starts_with("已暂停，但没能保存\n"),
        "{}",
        rig.last()
    );
    assert!(
        rig.gateway.pause_unsaved(),
        "the run ends without a restart"
    );
    rig.send("还在吗");
    assert_eq!(rig.tasks(), 0, "nothing forwarded");
    rig.gateway.resume_dispatch();
    assert!(
        rig.gateway.dispatch_paused(),
        "an earlier resume can never clear a pause that was not saved"
    );
}

#[test]
fn a_pause_in_the_saved_settings_holds_before_the_next_message() {
    use crate::gateway::Access;
    let rig = Rig::new();
    rig.access.pause().unwrap();
    rig.send("你好");
    assert!(rig.gateway.dispatch_paused());
    assert_eq!(rig.tasks(), 0);
    assert!(rig.last().contains("转发已暂停"), "{}", rig.last());
}

#[test]
fn queued_voice_keeps_its_chat_and_late_results_do_not_redirect_text() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold_chat(web());
    rig.send("读我刚发的文件");
    rig.codex.wait_for_jobs(1);

    rig.voice("只回复蓝天");
    assert!(rig.last().contains("语音待确认 · 支付"));
    rig.send("发送语音");
    assert_eq!(rig.last(), "支付 · 语音 #2　本机已排队，等上一条结束");
    rig.send("状态");
    assert!(rig.last().contains("当前　支付"));
    assert!(rig.last().contains("本机排队 1"));
    rig.send("任务");
    assert!(rig.last().contains("语音 #2　本机排队"));

    rig.send("切到 safe");
    let mark = rig.mark();
    rig.send("新会话的问题");
    assert!(rig.reply_after(mark).contains("安全聊天 · 任务 #3　已完成"));
    assert_eq!(rig.codex.jobs().len(), 2);

    let mark = rig.mark();
    rig.codex.release();
    assert!(rig.reply_after(mark).contains("支付 · 任务 #1　已完成"));
    let voice = rig.reply_after(mark + 1);
    assert!(voice.contains("支付 · 语音 #2　已完成"), "{voice}");
    assert!(voice.contains("当前仍在聊「安全聊天」。"), "{voice}");

    let mark = rig.mark();
    rig.send("继续");
    assert!(rig.reply_after(mark).contains("安全聊天 · 任务 #4　已完成"));
    assert_eq!(
        rig.codex.jobs(),
        [
            (web(), "读我刚发的文件".into()),
            (safe(), "新会话的问题".into()),
            (web(), "只回复蓝天".into()),
            (safe(), "继续".into()),
        ]
    );
}

#[test]
fn a_queued_request_is_refused_if_access_is_revoked_before_dispatch() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    rig.send("第一条");
    rig.codex.wait_for_jobs(1);
    rig.send("第二条");
    assert!(rig.last().contains("本机已排队"));
    rig.access.expire("web");
    let mark = rig.mark();
    rig.codex.release();
    assert!(rig.reply_after(mark).contains("结果没有发回"));
    assert!(rig.reply_after(mark + 1).contains("任务 #2　没有发送"));
    assert_eq!(rig.codex.jobs().len(), 1);
}

#[test]
fn excess_queue_entries_are_explicitly_refused_without_displacing_earlier_tasks() {
    let rig = Rig::new();
    select_web(&rig);
    rig.codex.hold();
    rig.send("第一条");
    rig.codex.wait_for_jobs(1);
    for n in 2..=5 {
        rig.send(&format!("消息 {n}"));
        assert!(rig.last().contains(&format!("任务 #{n}　本机已排队")));
    }
    rig.send("这一条放不下");
    assert!(rig.last().contains("待办已满"));
    let mark = rig.mark();
    rig.codex.release();
    assert!(rig.reply_after(mark + 4).contains("任务 #5　已完成"));
    assert_eq!(
        rig.codex
            .jobs()
            .into_iter()
            .map(|v| v.1)
            .collect::<Vec<_>>(),
        ["第一条", "消息 2", "消息 3", "消息 4", "消息 5"]
    );
}

#[test]
fn unavailable_words_answer_locally() {
    let rig = Rig::new();
    select_web(&rig);
    for word in ["收藏", "常用", "今日摘要", "最近", "上一页", "帮助", "状态"] {
        rig.send(word);
    }
    assert_eq!(rig.tasks(), 0);
    assert!(rig.codex.jobs().is_empty());
}

#[test]
fn slash_commands_recheck_access_and_bad_ones_pause() {
    let rig = Rig::new();
    rig.access.expire("web");
    rig.send("/ask web 你好");
    assert_eq!(rig.last(), "没有发送\n授权已失效，请在 Mac 上重新授权。");
    rig.send("/nonsense");
    assert!(
        rig.last().starts_with("没有发送\n不认识这个指令。"),
        "{}",
        rig.last()
    );
    rig.send("你好");
    assert_eq!(
        rig.tasks(),
        0,
        "nothing stays armed through a failed command"
    );
}

#[test]
fn status_only_conversations_still_say_the_task_finished() {
    let rig = Rig::new();
    select_web(&rig);
    rig.answer(Outcome::Done(StatusOnly::Chat));
    let mark = rig.mark();
    rig.send("跑测试");
    assert_eq!(
        rig.reply_after(mark),
        format!(
            "支付 · 任务 #1　已完成\n{}",
            StatusOnly::Chat.line(PhoneLanguage::Chinese)
        )
    );
}

#[test]
fn dot_replies_follow_pause() {
    let rig = Rig::new();
    rig.gateway.deliver_dot_reply("ctx", "发布提醒：周五上线");
    assert_eq!(rig.last(), "Dot　回复\n\n发布提醒：周五上线");
    rig.send("暂停");
    let delivery = rig.gateway.deliver_dot_reply("ctx", "第二条提醒");
    assert_eq!(delivery, crate::wechat::Delivery::Failed);
    assert_eq!(rig.last(), "Dot　回复\n转发已暂停，回复没有发回。");
}

#[test]
fn dot_is_named_dot_and_former_names_still_reach_it() {
    for word in ["Dot", "dot", "小点"] {
        let rig = Rig::with_dot();
        select_web(&rig);
        rig.send(word);
        assert!(
            rig.last().contains("请发要给 Dot 的内容。"),
            "{word}: {}",
            rig.last()
        );
        rig.send("帮助");
        assert!(rig.last().contains("Dot"), "{}", rig.last());
    }
    let rig = Rig::with_dot();
    rig.gateway.deliver_dot_reply("ctx", "发布提醒：周五上线");
    for text in rig.sent() {
        assert!(!text.contains("小点"), "{text}");
    }
}

#[test]
fn a_navigation_word_that_fails_pauses_instead_of_misrouting() {
    // Each of these looks like a request to go somewhere else. When it
    // cannot be carried out, the next plain text must not reach 支付.
    for word in [
        "切到",
        "切换到",
        "切到 不存在",
        "Dot",
        "小点",
        "今日消息",
        "追问",
        "1",
    ] {
        let rig = Rig::new();
        select_web(&rig);
        rig.send(word);
        assert!(rig.last().contains("转发已暂停"), "{word}: {}", rig.last());
        rig.send("这条原本想发别处");
        assert_eq!(rig.tasks(), 0, "{word} let text through");
        assert!(
            rig.last().starts_with("没有发送\n"),
            "{word}: {}",
            rig.last()
        );
    }
}

#[test]
fn favorites_are_kept_listed_and_removed() {
    let rig = Rig::new();
    rig.send("常用");
    assert!(rig.last().starts_with("还没有收藏\n"), "{}", rig.last());
    select_web(&rig);
    rig.send("收藏");
    assert_eq!(
        rig.last(),
        "支付\n已收藏。发「常用」可以选回来，wx2gpt 重启后清空。"
    );
    rig.send("收藏");
    assert_eq!(rig.last(), "支付\n已经在收藏里。");
    rig.send("常用");
    let n = rig.number_of("支付");
    rig.send(&n);
    assert!(rig.last().starts_with("支付\n已切换"), "{}", rig.last());
    rig.send("取消收藏");
    assert_eq!(rig.last(), "支付\n已取消收藏。");
    rig.send("常用");
    assert!(rig.last().starts_with("还没有收藏\n"), "{}", rig.last());
}

#[test]
fn menus_leave_out_conversations_whose_grant_ended() {
    let rig = Rig::new();
    rig.access.expire("web");
    rig.send("切换");
    assert!(!rig.last().contains("支付"), "{}", rig.last());
    rig.send("切到 支付");
    rig.send("你好");
    assert_eq!(rig.tasks(), 0);
}

#[test]
fn a_grant_that_ends_on_its_own_is_forgotten_everywhere() {
    let rig = Rig::new();
    select_web(&rig);
    rig.send("收藏");
    rig.access.expire("web");
    for word in ["状态", "切换", "常用", "取消", "返回"] {
        rig.send(word);
        assert!(!rig.last().contains("支付"), "{word}: {}", rig.last());
    }
    rig.send("你好");
    assert_eq!(rig.tasks(), 0);
}

#[test]
fn switching_by_nickname_or_alias_reaches_the_same_chat() {
    for command in ["切到 支付", "切到 web"] {
        let rig = Rig::new();
        rig.send(command);
        assert!(
            rig.last().starts_with("支付\n已切换"),
            "{command}: {}",
            rig.last()
        );
        let mark = rig.mark();
        rig.send("跑一下");
        rig.reply_after(mark);
        assert_eq!(rig.codex.jobs(), vec![(web(), "跑一下".to_owned())]);
    }
}

#[test]
fn text_written_before_a_permission_change_never_runs() {
    let rig = Rig::with_since(platform::now_ms() + 60_000);
    rig.send("整理下载文件夹");
    assert!(rig.last().contains("早于权限更改"), "{}", rig.last());
    assert!(rig.codex.jobs().is_empty());
    let fresh = Rig::with_since(platform::now_ms().saturating_sub(60_000));
    fresh.send("你好");
    assert!(!fresh.last().contains("早于权限更改"), "{}", fresh.last());
}

#[test]
fn the_default_chat_cannot_be_named_by_its_internal_alias() {
    let rig = Rig::with_default_chat(0);
    rig.send(&format!("/use {INTERNAL_DEFAULT}"));
    assert!(rig.last().contains("没有找到"), "{}", rig.last());
    rig.send(&format!("/ask {INTERNAL_DEFAULT} 整理下载文件夹"));
    assert!(rig.last().contains("没有这个别名"), "{}", rig.last());
    rig.send(&format!("/status {INTERNAL_DEFAULT}"));
    assert!(rig.last().contains("没有这个别名"), "{}", rig.last());
    rig.send(&format!("/stop {INTERNAL_DEFAULT} 1234"));
    assert!(rig.last().contains("没有这个别名"), "{}", rig.last());
    rig.send("/routes");
    assert!(rig.last().contains("默认聊天"), "{}", rig.last());
    assert!(!rig.last().contains(INTERNAL_DEFAULT), "{}", rig.last());
    // Its handle still reaches it for /stop.
    rig.send("/stop 默认 1234");
    assert!(!rig.last().contains("没有这个别名"), "{}", rig.last());
    assert!(rig.codex.jobs().is_empty());
}

#[test]
fn no_message_older_than_the_level_acts_whatever_it_names() {
    let now = platform::now_ms();
    for text in [
        "/ask safe 你好",
        "/use safe",
        "/stop 默认 1234",
        "切换",
        "1",
    ] {
        let rig = Rig::with_default_chat(now + 60_000);
        rig.send(text);
        assert!(
            rig.last().contains("早于权限更改"),
            "{text}: {}",
            rig.last()
        );
        assert!(rig.codex.jobs().is_empty());
    }
}

#[test]
fn changes_need_a_finished_task_and_the_mac_opt_in() {
    let rig = Rig::new();
    // Nothing selected, no task list: never a guess.
    rig.send("变更");
    assert!(rig.last().contains("先切到一个共享会话"), "{}", rig.last());
    rig.send("变更 1");
    assert!(rig.last().contains("先发「任务」"), "{}", rig.last());
    // A task in the selected conversation.
    rig.send("切换");
    let n = rig.number_of("支付");
    rig.send(&n);
    let mark = rig.mark();
    rig.send("修一下支付");
    assert!(rig.reply_after(mark).contains("支付测试全部通过"));
    // Off unless the grant opted in on the Mac: never fetched, never sent.
    rig.send("变更");
    assert!(rig.last().contains("没有开启回传"), "{}", rig.last());
    // A number only from the delivered task list.
    rig.send("任务");
    let list = rig.last();
    let n = list
        .lines()
        .find_map(|l| {
            let n: String = l.chars().take_while(char::is_ascii_digit).collect();
            (!n.is_empty()).then_some(n)
        })
        .unwrap_or_else(|| panic!("no number in:\n{list}"));
    rig.send(&format!("变更 {n}"));
    assert!(rig.last().contains("没有开启回传"), "{}", rig.last());
    rig.send("变更 99");
    assert!(rig.last().contains("没有这个编号"), "{}", rig.last());
    // After leaving the conversation, its task is not sent by default.
    rig.send("退出");
    rig.send("变更");
    assert!(rig.last().contains("先切到一个共享会话"), "{}", rig.last());
    assert!(crate::platform::lock(&rig.phone.files).is_empty());
}

/// Waits until `check` holds, for up to five seconds.
fn eventually(check: impl Fn() -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !check() && std::time::Instant::now() < end {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    check()
}

#[test]
fn deliver_sends_only_the_files_the_task_saved_in_its_own_folder() {
    use std::os::unix::fs::DirBuilderExt;
    let project = std::env::temp_dir().join(format!(
        "wx2gpt-deliver-flow-{}",
        platform::hex(&platform::random::<8>().unwrap())
    ));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&project)
        .unwrap();
    let project = project.canonicalize().unwrap();
    let rig = Rig::with_results(project.to_str().unwrap());
    let files = || platform::lock(&rig.phone.files).clone();
    // Not in a shared conversation: refused, and the text goes nowhere.
    rig.send("验收 截一张登录页的图");
    assert!(rig.last().contains("验收只用于共享会话"), "{}", rig.last());
    rig.send("验收");
    assert!(rig.last().contains("后面写要交付什么"), "{}", rig.last());
    assert!(rig.codex.jobs().is_empty());
    rig.send("取消");

    select_web(&rig);
    *platform::lock(&rig.codex.saves) = vec![
        ("login.png".into(), b"\x89PNG\r\n\x1a\nsynthetic".to_vec()),
        ("notes.txt".into(), b"All checks pass.\n".to_vec()),
        (
            "leak.txt".into(),
            b"PASSWORD=internal-test-value\n".to_vec(),
        ),
    ];
    let mark = rig.mark();
    rig.send("验收 截一张登录页的图");
    assert!(rig.reply_after(mark).contains("支付测试全部通过"));
    let summary = rig.reply_after(mark + 1);
    assert!(summary.contains("2 个文件"), "{summary}");
    assert!(summary.contains("未发送 1 个：可能含凭据"), "{summary}");
    assert!(eventually(|| files().len() == 2), "{:?}", files());
    assert_eq!(files()[0].0, "image");
    assert_eq!(files()[1], ("file".to_owned(), 17));
    let (target, text) = rig.codex.jobs().pop().unwrap();
    assert_eq!(target, web());
    assert!(text.starts_with("截一张登录页的图\n\n[wx2gpt delivery]"));
    // Everything the task saved is removed, then the empty folders.
    let root = project.join(".wx2gpt-deliver");
    assert!(eventually(|| !root.exists()));

    // Codex now reports another account: the files are not sent.
    rig.codex
        .account_changed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let mark = rig.mark();
    rig.send("验收 再截一张");
    assert!(
        rig.reply_after(mark + 1).contains("回传已不被允许"),
        "{:?}",
        rig.sent()
    );
    assert_eq!(files().len(), 2);
    assert!(eventually(|| !root.exists()));

    // Access changes while Codex is checked just before the first upload
    // (the check after the one that starts delivery): nothing is sent.
    rig.codex
        .account_changed
        .store(false, std::sync::atomic::Ordering::SeqCst);
    *platform::lock(&rig.codex.change_on_check) = Some((2, rig.access.clone()));
    rig.send("验收 第三次");
    assert!(eventually(|| !root.exists()));
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(files().len(), 2);
    std::fs::remove_dir(&project).unwrap();
}
