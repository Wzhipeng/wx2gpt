//! Exact phone text for the approved samples, and the answer formatter.

use std::time::Instant;

use super::answer::{plain_text, shorten, MAX_ANSWER_CHARS};
use super::*;

const ZH: PhoneLanguage = PhoneLanguage::Chinese;
const EN: PhoneLanguage = PhoneLanguage::English;
const SOURCE: &str = "商城 · 支付异常";

#[test]
fn approved_result_samples() {
    assert_eq!(
        Outcome::Answer("支付测试全部通过。".into())
            .message(ZH, SOURCE)
            .render(),
        "商城 · 支付异常　已完成\n\n支付测试全部通过。"
    );
    assert_eq!(
        Outcome::Answer("支付测试全部通过。".into())
            .message(ZH, SOURCE)
            .section("当前仍在聊「数据平台 · 昨日报表」。")
            .render(),
        "商城 · 支付异常　已完成\n\n支付测试全部通过。\n\n当前仍在聊「数据平台 · 昨日报表」。"
    );
    assert_eq!(
        Outcome::Done(StatusOnly::Chat).message(ZH, SOURCE).render(),
        "商城 · 支付异常　已完成\n仅发送状态。要看回答，在 Mac 的「会话」中点「仅状态」，改为「状态和回答」。"
    );
    assert_eq!(
        Outcome::NotSent(NotSent::Busy).message(ZH, SOURCE).render(),
        "商城 · 支付异常　处理中\n这条没有发送。等上一条完成后再发。"
    );
    let unknown = Outcome::Unknown(Unknown::NoAck)
        .message(ZH, SOURCE)
        .render();
    assert!(
        unknown.starts_with("商城 · 支付异常　结果未知\n"),
        "{unknown}"
    );
    assert!(
        unknown.ends_with("\n\n请先到 Codex 查看，避免重复提交。"),
        "{unknown}"
    );
}

#[test]
fn a_hidden_answer_says_whose_setting_or_that_it_was_unverified() {
    for lang in [ZH, PhoneLanguage::English] {
        let lines: Vec<String> = [
            Outcome::Done(StatusOnly::Chat),
            Outcome::Done(StatusOnly::Project),
            Outcome::Done(StatusOnly::ChatInProject),
            Outcome::Unverified,
        ]
        .iter()
        .map(|o| {
            let text = o.message(lang, SOURCE).render();
            assert!(
                text.starts_with(&format!("{SOURCE}{}", lang.state_gap())),
                "{text}"
            );
            assert_eq!(text.lines().count(), 2, "one head, one reason: {text}");
            text
        })
        .collect();
        // Each reason is different; a status-only choice names Conversations
        // on the Mac, an unverified answer never claims to be a choice.
        for (i, a) in lines.iter().enumerate() {
            assert!(lines[i + 1..].iter().all(|b| a != b));
        }
        for text in &lines[..3] {
            assert!(
                text.contains(lang.pick("「会话」", "Conversations")),
                "{text}"
            );
        }
        assert!(
            !lines[3].contains(lang.pick("仅状态", "Status only")),
            "{}",
            lines[3]
        );
        assert!(
            lines[1].contains(lang.pick("项目", "project")),
            "{}",
            lines[1]
        );
        assert!(lines[2].contains(lang.pick("单独", "own")), "{}", lines[2]);
    }
}

#[test]
fn a_paused_result_keeps_its_state_and_drops_the_answer() {
    let held = Outcome::Answer("secret plan".into()).without_body();
    assert_eq!(held, Outcome::Withheld);
    let text = held.message(ZH, SOURCE).render();
    assert!(text.starts_with("商城 · 支付异常　已完成\n"));
    assert!(!text.contains("secret plan"));
    assert_eq!(Outcome::Failed.without_body(), Outcome::Failed);
}

#[test]
fn approved_menu_sample() {
    let msg = Message::head("切换会话")
        .section(numbered_list(
            ZH,
            [
                (1, "数据平台 · 昨日报表"),
                (2, "商城 · 支付异常"),
                (3, "项目 · 商城"),
            ],
        ))
        .next("回复编号选择，或发「取消」。");
    assert_eq!(
        msg.render(),
        "切换会话\n\n1  数据平台 · 昨日报表\n2  商城 · 支付异常\n3  项目 · 商城\n\n回复编号选择，或发「取消」。"
    );
}

#[test]
fn english_uses_its_own_gap_and_quotes() {
    assert_eq!(
        Outcome::Stopped.message(EN, "Shop · Payments").render(),
        "Shop · Payments: stopped"
    );
    assert_eq!(EN.quote("cancel"), "\"cancel\"");
    assert_eq!(ZH.quote("取消"), "「取消」");
}

#[test]
fn messages_have_single_blank_lines_and_one_next_step() {
    let msg = Message::head("没有发送")
        .line("")
        .section("  \n")
        .next("first")
        .next("second")
        .render();
    assert_eq!(msg, "没有发送\n\nsecond");
}

#[test]
fn markdown_becomes_plain_text() {
    let raw = "## 结果\n\n**通过** 12 项，详见 [报告](https://example.invalid/r)。\n\n---\n\n| 项目 | 状态 |\n|---|---|\n| 支付 | 通过 |\n\n* 第一\n> 引用\n\n```\nlet x = **y**;\n```";
    assert_eq!(
        plain_text(raw),
        "结果\n\n通过 12 项，详见 报告 (https://example.invalid/r)。\n\n项目 · 状态\n支付 · 通过\n\n- 第一\n引用\n\nlet x = **y**;"
    );
}

#[test]
fn comparisons_and_math_survive() {
    for line in [
        ">= 95% 方可发布",
        ">0 次失败就报警",
        "> 30 秒为超时",
        "+ 2 再乘 3",
        "2**10 = 1024",
        "x > y",
    ] {
        assert_eq!(plain_text(line), line, "{line}");
    }
    assert_eq!(plain_text("> 注意备份"), "注意备份");
}

#[test]
fn only_a_closed_label_followed_by_a_target_is_a_link() {
    assert_eq!(
        plain_text("[状态] 验收报告 [文件](https://example.invalid/docs)"),
        "[状态] 验收报告 文件 (https://example.invalid/docs)"
    );
    assert_eq!(plain_text("[a [b](c)"), "[a b");
    assert_eq!(plain_text("见 [日志](/tmp/x.log)"), "见 日志");
    assert_eq!(plain_text("[签名](https://s.invalid/o?sig=1)"), "签名");
    assert_eq!(plain_text("[] (x) [y]"), "[] (x) [y]");
}

#[test]
fn unmatched_brackets_take_linear_time() {
    let text = "[".repeat(80_000);
    let started = Instant::now();
    assert_eq!(plain_text(&text), text);
    assert!(
        started.elapsed().as_millis() < 200,
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn long_answers_are_cut_at_a_boundary_with_a_note() {
    let raw = "第一段。\n".repeat(400);
    let body = answer_body(ZH, &raw, Source::Codex);
    assert!(body.ends_with("\n\n（后面还有内容，请到 Codex 查看全文。）"));
    assert!(body.chars().count() < MAX_ANSWER_CHARS + 40);
    let (cut, shortened) = shorten("alpha beta gamma", 13);
    assert!(shortened);
    assert_eq!(cut, "alpha beta");
    let (whole, shortened) = shorten("短", 5);
    assert_eq!((whole.as_str(), shortened), ("短", false));
}

#[test]
fn an_answer_with_no_text_says_so_instead_of_a_bare_state() {
    for raw in ["", "  \n  ", "```\n```", "---\n\n***", "|---|---|"] {
        assert_eq!(
            answer_body(ZH, raw, Source::Codex),
            "回答里没有文字。请到 Codex 查看。",
            "{raw:?}"
        );
        assert_eq!(
            answer_body(EN, raw, Source::Dot),
            "The reply had no text. Check it in Dot.",
            "{raw:?}"
        );
    }
    // A credential is still screened before formatting.
    assert_eq!(
        answer_body(ZH, "```\n密码：CASE77777\n```", Source::Codex),
        "回答里可能有密钥，没有发回。请到 Codex 查看。"
    );
}

#[test]
fn credentials_are_withheld_in_the_phone_language() {
    assert_eq!(
        answer_body(ZH, "密码：CASE77777", Source::Codex),
        "回答里可能有密钥，没有发回。请到 Codex 查看。"
    );
    assert_eq!(
        answer_body(EN, "token: hunter2", Source::Codex),
        "The answer may contain a credential, so it was not sent. Read it in Codex."
    );
    // Removing decoration cannot join pieces into a key that slips through.
    for raw in [
        "sk-**abcd1234efgh**",
        "**sk-**abcd1234efgh",
        "[sk-](x)abcd1234efgh",
    ] {
        assert!(
            !answer_body(ZH, raw, Source::Codex).contains("abcd1234efgh"),
            "{raw}"
        );
    }
    // A Dot reply points back to Dot, not Codex.
    assert_eq!(
        answer_body(ZH, "密码：CASE77777", Source::Dot),
        "回复里可能有密钥，没有发回。请在 Dot 里查看。"
    );
    assert_eq!(
        answer_body(ZH, "日志见/tmp/CASE55555/a.png，已生成。", Source::Codex),
        "日志见[path]，已生成。"
    );
}

#[test]
fn excerpts_are_one_short_line() {
    assert_eq!(
        excerpt("# 标题\n\n正文一\n正文二", 20).as_deref(),
        Some("标题 正文一 正文二")
    );
    assert_eq!(excerpt("一二三四五六", 4).as_deref(), Some("一二三四…"));
    assert_eq!(excerpt("  \n ", 10), None);
    assert_eq!(excerpt("密钥 = abcd1234", 10), None);
}

/// thread/start without a usable receipt: the user is told creation is
/// unknown, that the first message was not sent, and to check Codex first.
#[test]
fn an_unconfirmed_creation_says_to_check_codex_first() {
    let zh = Outcome::Unknown(Unknown::CreateUnconfirmed)
        .message(ZH, SOURCE)
        .render();
    assert!(zh.contains("第一条消息没有发送"), "{zh}");
    assert!(zh.ends_with("请先到 Codex 查看，避免重复提交。"), "{zh}");
    let en = Outcome::Unknown(Unknown::CreateUnconfirmed)
        .message(EN, SOURCE)
        .render();
    assert!(en.contains("first message was not sent"), "{en}");
    assert!(en.ends_with("Check Codex before sending it again."), "{en}");
    let shared = Outcome::NotSent(NotSent::RootShared)
        .message(EN, SOURCE)
        .render();
    assert!(shared.contains("overlaps another project"), "{shared}");
}
