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
    Today,
    Check,
    Pause,
    Dot,
    DotInbox,
    FollowUp,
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
}

const LITERAL: [&str; 4] = ["原文：", "原文:", "literal:", "literal："];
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
    (&["任务", "tasks"], Intent::Tasks),
    (&["今日", "今天", "今日摘要", "today"], Intent::Today),
    (&["检查", "check"], Intent::Check),
    (&["暂停", "pause"], Intent::Pause),
    (&["小点", "dot"], Intent::Dot),
    (
        &["今日消息", "小点消息", "dot inbox", "dot messages"],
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
fn bare(text: &str) -> &str {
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

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

/// Parses one whole message. `None` means ordinary text.
pub(in crate::gateway) fn parse(text: &str) -> Option<Intent> {
    let trimmed = text.trim_matches(space);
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
    let word = bare(trimmed);
    let lower = word.to_ascii_lowercase();
    if let Some((_, intent)) = WORDS
        .iter()
        .find(|(names, _)| names.contains(&lower.as_str()))
    {
        return Some(intent.clone());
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
