//! Phone words. Only an exact whole message is a word; anything else is
//! ordinary text. Chinese words are the primary path, English words and
//! slash commands keep working. Trailing IME punctuation and full-width
//! digits are accepted, so "切换。" and "２" work.

/// What a whole message asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Intent {
    Switch,
    /// Search the granted names: "切到商城".
    Find(String),
    /// Send only the next message somewhere else.
    Once,
    Previous,
    Cancel,
    Back,
    Exit,
    Help,
    Status,
    Next,
    PreviousPage,
    /// Up to three recently used conversations.
    Recent,
    /// Keep the selected conversation among favorites.
    Pin,
    /// Choose from favorites.
    Pins,
    /// Remove the selected conversation from favorites.
    Unpin,
    New,
    Rename,
    Confirm,
    Tasks,
    Recover(Option<usize>),
    Today,
    Check,
    Pause,
    Dot,
    DotInbox,
    FollowUp,
    /// "变更" / "diff", optionally with the task's number in `任务`.
    Changes(Option<usize>),
    /// "验收 …" / "deliver …": a request whose files come back when done.
    Deliver(String),
    /// "同意 K7Q2MX" / "拒绝 K7Q2MX": answers the waiting command approval.
    /// The bare word has no code and is ordinary text unless one waits.
    Approval {
        approve: bool,
        code: Option<String>,
    },
    Number(usize),
    /// "原文：…": the rest is ordinary text, even if it is a word.
    Literal(String),
    /// A reserved prefix with an unusable rest. Never sent anywhere.
    Malformed(Malformed),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Malformed {
    EmptyLiteral,
    SlashLiteral,
    EmptyFind,
    EmptyDeliver,
    /// "同意"/"拒绝" with something code-like that is not exactly one code.
    ApprovalCode,
}

const LITERAL: [&str; 4] = ["原文：", "原文:", "literal:", "literal："];
const APPROVE: [&str; 2] = ["同意", "approve"];
const DENY: [&str; 2] = ["拒绝", "deny"];
/// Approval codes are this many letters and digits.
const CODE_LEN: usize = 6;

/// Needs a separator, so "验收标准是什么" stays ordinary text.
const DELIVER: [&str; 6] = [
    "验收 ",
    "验收：",
    "验收:",
    "deliver ",
    "deliver:",
    "deliver：",
];
const CHANGES: [&str; 4] = ["变更", "改动", "diff", "changes"];
const FIND: [&str; 5] = ["切换到", "切到", "switch to ", "go to ", "find "];

const WORDS: &[(&[&str], Intent)] = &[
    (
        &["菜单", "切换", "换项目", "换会话", "menu", "switch"],
        Intent::Switch,
    ),
    (&["只问", "只问一次", "once", "ask once"], Intent::Once),
    (&["上一个", "previous", "prev"], Intent::Previous),
    (&["取消", "cancel"], Intent::Cancel),
    (&["返回", "back"], Intent::Back),
    (
        &[
            "退出",
            "返回默认聊天",
            "退出项目",
            "普通聊天",
            "exit",
            "back to default chat",
            "exit project",
            "normal chat",
        ],
        Intent::Exit,
    ),
    (&["帮助", "help"], Intent::Help),
    (&["状态", "status"], Intent::Status),
    (&["下一页", "下页", "next"], Intent::Next),
    (&["上一页", "上页", "prev page"], Intent::PreviousPage),
    (&["最近", "recent"], Intent::Recent),
    (&["收藏", "favorite"], Intent::Pin),
    (&["常用", "favorites"], Intent::Pins),
    (&["取消收藏", "unfavorite"], Intent::Unpin),
    (&["新建", "new"], Intent::New),
    (&["改名", "重命名", "rename"], Intent::Rename),
    (&["确认", "confirm"], Intent::Confirm),
    (&["任务", "进度", "tasks", "progress"], Intent::Tasks),
    (&["今日", "今天", "今日摘要", "today"], Intent::Today),
    (&["检查", "check"], Intent::Check),
    (&["暂停", "pause"], Intent::Pause),
    // "小点" and "小点消息" are former names, kept only as input so that an
    // old habit never reaches another target. Replies always say "Dot".
    (&["dot", "小点"], Intent::Dot),
    (
        &["今日消息", "dot inbox", "dot messages", "小点消息"],
        Intent::DotInbox,
    ),
    (&["追问", "follow up"], Intent::FollowUp),
];

/// Punctuation an input method may add at the end of a word.
fn trailing_punct(c: char) -> bool {
    matches!(
        c,
        '。' | '．' | '.' | '！' | '!' | '？' | '?' | '～' | '~' | '，' | ',' | '、' | '；' | ';'
    )
}

fn space(c: char) -> bool {
    c.is_whitespace() || c == '\u{3000}'
}

/// Trims spaces (including the ideographic space) and trailing IME punctuation.
pub(in crate::gateway) fn bare(text: &str) -> &str {
    text.trim_matches(space)
        .trim_end_matches(trailing_punct)
        .trim_matches(space)
}

/// Up to three digits, ASCII or full-width.
fn number(text: &str) -> Option<usize> {
    let digits: String = text
        .chars()
        .map(|c| match c {
            '０'..='９' => char::from_u32(c as u32 - '０' as u32 + '0' as u32).unwrap_or(c),
            _ => c,
        })
        .collect();
    (!digits.is_empty() && digits.len() <= 3 && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

/// Looks like an approval code: 4 to 8 ASCII letters and digits, with a
/// digit or all in capitals ("K7Q2MX", "ABCDEF"), not an ordinary word.
pub(in crate::gateway) fn code_like(token: &str) -> bool {
    (4..=8).contains(&token.len())
        && token.bytes().all(|b| b.is_ascii_alphanumeric())
        && (token.bytes().any(|b| b.is_ascii_digit())
            || token.bytes().all(|b| b.is_ascii_uppercase()))
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Parses one whole message. `None` means ordinary text.
pub(in crate::gateway) fn parse(text: &str) -> Option<Intent> {
    let trimmed = text.trim_matches(space);
    let word = bare(trimmed);
    for key in ["取回", "result"] {
        if let Some(rest) = strip_prefix_ci(word, key) {
            if rest.is_empty() {
                return Some(Intent::Recover(None));
            }
            if rest.starts_with(space) || number(rest).is_some() {
                return Some(Intent::Recover(Some(number(rest.trim()).unwrap_or(0))));
            }
        }
    }
    if let Some(rest) = LITERAL.iter().find_map(|p| strip_prefix_ci(trimmed, p)) {
        let rest = rest.trim_matches(space);
        return Some(if rest.is_empty() {
            Intent::Malformed(Malformed::EmptyLiteral)
        } else if rest.starts_with('/') {
            Intent::Malformed(Malformed::SlashLiteral)
        } else {
            Intent::Literal(rest.to_owned())
        });
    }
    if let Some(rest) = DELIVER.iter().find_map(|p| strip_prefix_ci(trimmed, p)) {
        let rest = rest.trim_matches(space);
        return Some(if rest.is_empty() {
            Intent::Malformed(Malformed::EmptyDeliver)
        } else {
            Intent::Deliver(rest.to_owned())
        });
    }
    if ["验收", "deliver"]
        .iter()
        .any(|w| word.eq_ignore_ascii_case(w))
    {
        return Some(Intent::Malformed(Malformed::EmptyDeliver));
    }
    let lower = word.to_ascii_lowercase();
    if let Some((_, intent)) = WORDS
        .iter()
        .find(|(names, _)| names.contains(&lower.as_str()))
    {
        return Some(intent.clone());
    }
    // "变更", "变更 2", "diff 3": a task's changes.
    if let Some(rest) = CHANGES.iter().find_map(|p| strip_prefix_ci(word, p)) {
        let rest = bare(rest);
        if rest.is_empty() {
            return Some(Intent::Changes(None));
        }
        if let Some(n) = number(rest).filter(|n| *n > 0) {
            return Some(Intent::Changes(Some(n)));
        }
    }
    // "同意", "同意 K7Q2MX", "deny k7q2mx": nothing else, so "同意你的看法"
    // stays ordinary text.
    for (words, approve) in [(APPROVE, true), (DENY, false)] {
        if let Some(rest) = words.iter().find_map(|p| strip_prefix_ci(word, p)) {
            let rest = rest.trim_matches(space);
            if rest.is_empty() {
                return Some(Intent::Approval {
                    approve,
                    code: None,
                });
            }
            // A code-like word ("K7Q2M", "K7Q2MX now") that is not exactly
            // one code is a mistyped answer: refused, never chat.
            let first = rest.split(space).next().unwrap_or(rest);
            if code_like(first) {
                return Some(if first.len() == CODE_LEN && first == rest {
                    Intent::Approval {
                        approve,
                        code: Some(first.to_owned()),
                    }
                } else {
                    Intent::Malformed(Malformed::ApprovalCode)
                });
            }
        }
    }
    if let Some(rest) = FIND.iter().find_map(|p| strip_prefix_ci(word, p)) {
        let query = bare(rest);
        return Some(if query.is_empty() {
            Intent::Malformed(Malformed::EmptyFind)
        } else {
            Intent::Find(query.to_owned())
        });
    }
    number(word).map(Intent::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_words_with_ime_punctuation() {
        assert_eq!(parse("切换"), Some(Intent::Switch));
        assert_eq!(parse(" 切换。"), Some(Intent::Switch));
        assert_eq!(parse("换会话！"), Some(Intent::Switch));
        assert_eq!(parse("只问一次"), Some(Intent::Once));
        assert_eq!(parse("上一个？"), Some(Intent::Previous));
        assert_eq!(parse("\u{3000}取消\u{3000}"), Some(Intent::Cancel));
        assert_eq!(parse("今日消息"), Some(Intent::DotInbox));
        assert_eq!(parse("今日"), Some(Intent::Today));
        assert_eq!(parse("追问"), Some(Intent::FollowUp));
        assert_eq!(parse("２"), Some(Intent::Number(2)));
        assert_eq!(parse("12。"), Some(Intent::Number(12)));
        assert_eq!(parse("1234"), None);
    }

    #[test]
    fn dot_is_one_word_in_any_case_and_former_names_still_work() {
        for word in ["Dot", "dot", "DOT", "Dot。", "小点"] {
            assert_eq!(parse(word), Some(Intent::Dot), "{word}");
        }
        for word in ["今日消息", "Dot inbox", "dot messages", "小点消息"] {
            assert_eq!(parse(word), Some(Intent::DotInbox), "{word}");
        }
    }

    #[test]
    fn english_words_still_work() {
        assert_eq!(parse("Menu"), Some(Intent::Switch));
        assert_eq!(parse("exit"), Some(Intent::Exit));
        assert_eq!(parse("Switch to shop"), Some(Intent::Find("shop".into())));
        assert_eq!(parse("STATUS"), Some(Intent::Status));
    }

    #[test]
    fn return_words_are_exact_whole_messages() {
        for word in [
            "返回默认聊天",
            "退出项目。",
            "普通聊天",
            "Back to default chat",
            "exit project",
            "NORMAL CHAT",
        ] {
            assert_eq!(parse(word), Some(Intent::Exit), "{word}");
        }
        for text in [
            "请返回默认聊天",
            "返回默认聊天吧然后看看",
            "“返回默认聊天”",
            "go back to default chat",
            "normal chat please",
            "原文：返回默认聊天",
        ] {
            assert_ne!(parse(text), Some(Intent::Exit), "{text}");
        }
    }

    #[test]
    fn changes_take_an_optional_task_number_only() {
        assert_eq!(parse("变更"), Some(Intent::Changes(None)));
        assert_eq!(parse("diff。"), Some(Intent::Changes(None)));
        assert_eq!(parse("变更 2"), Some(Intent::Changes(Some(2))));
        assert_eq!(parse("Diff ３"), Some(Intent::Changes(Some(3))));
        for text in ["变更一下配置", "diff the two files", "变更 0", "改动很大"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn approvals_take_a_six_character_code_or_nothing() {
        let yes = |code: Option<&str>| {
            Some(Intent::Approval {
                approve: true,
                code: code.map(str::to_owned),
            })
        };
        assert_eq!(parse("同意 K7Q2MX"), yes(Some("K7Q2MX")));
        assert_eq!(parse("同意K7Q2MX。"), yes(Some("K7Q2MX")));
        assert_eq!(parse("Approve k7q2mx"), yes(Some("k7q2mx")));
        assert_eq!(parse("同意"), yes(None));
        assert_eq!(
            parse("拒绝 K7Q2MX"),
            Some(Intent::Approval {
                approve: false,
                code: Some("K7Q2MX".into())
            })
        );
        // Every code the gateway can generate is still an answer when typed
        // in lower case, never chat: each has a digit somewhere.
        for at in 0..CODE_LEN {
            let mut code: Vec<u8> = b"cwtdfy".to_vec();
            code[at] = b'7';
            let code = String::from_utf8(code).unwrap();
            for word in ["同意", "approve"] {
                assert_eq!(parse(&format!("{word} {code}")), yes(Some(&code)));
            }
        }
        for _ in 0..500 {
            let code = crate::platform::approval_code().unwrap().to_lowercase();
            assert_eq!(parse(&format!("同意 {code}")), yes(Some(&code)));
        }
        for text in [
            "同意你的看法",
            "approve the plan please",
            "deny it",
            "同意 好的",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
        // Mistyped answers are refused, never ordinary text.
        for text in [
            "拒绝 K7Q2M",
            "approve K7Q2MX now",
            "同意K7Q2MX1",
            "deny ABCD",
        ] {
            assert_eq!(
                parse(text),
                Some(Intent::Malformed(Malformed::ApprovalCode)),
                "{text}"
            );
        }
    }

    #[test]
    fn deliver_needs_a_separator_and_text() {
        assert_eq!(
            parse("验收 截一张登录页的图"),
            Some(Intent::Deliver("截一张登录页的图".into()))
        );
        assert_eq!(
            parse("验收：导出报告。"),
            Some(Intent::Deliver("导出报告。".into()))
        );
        assert_eq!(
            parse("Deliver: screenshot of the login page"),
            Some(Intent::Deliver("screenshot of the login page".into()))
        );
        for text in ["验收", "验收：", "deliver  "] {
            assert_eq!(
                parse(text),
                Some(Intent::Malformed(Malformed::EmptyDeliver)),
                "{text}"
            );
        }
        for text in ["验收标准是什么", "delivery date?", "原文：验收 x"] {
            assert!(!matches!(parse(text), Some(Intent::Deliver(_))), "{text}");
        }
    }

    #[test]
    fn find_and_literal_prefixes() {
        assert_eq!(parse("切到数据平台"), Some(Intent::Find("数据平台".into())));
        assert_eq!(parse("切到 商城。"), Some(Intent::Find("商城".into())));
        assert_eq!(parse("切到"), Some(Intent::Malformed(Malformed::EmptyFind)));
        assert_eq!(parse("原文：切换"), Some(Intent::Literal("切换".into())));
        assert_eq!(parse("原文: 2"), Some(Intent::Literal("2".into())));
        assert_eq!(
            parse("原文："),
            Some(Intent::Malformed(Malformed::EmptyLiteral))
        );
        assert_eq!(
            parse("原文：/stop"),
            Some(Intent::Malformed(Malformed::SlashLiteral))
        );
    }

    #[test]
    fn ordinary_text_is_not_a_word() {
        for text in [
            "切换一下数据库连接",
            "请帮我看看任务",
            "2 个问题",
            "status of build",
            "原文",
            "取消吧",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}
