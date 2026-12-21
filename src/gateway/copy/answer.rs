//! Model answers as plain phone text. The text is screened and redacted
//! first, then Markdown decoration is removed outside code blocks, and only
//! then is it shortened, at a line or word boundary, with a note saying
//! where to read the rest. Code lines and numbers are never rewritten.

use crate::redaction;

use super::PhoneLanguage;

/// Characters of answer text in one message; the whole message stays well
/// below the transport cap.
pub(in crate::gateway) const MAX_ANSWER_CHARS: usize = 1200;

/// Where the full text of an answer can be read when the phone gets less.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Source {
    Codex,
    Dot,
}

impl Source {
    fn withheld(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Source::Codex => lang.pick(
                "回答里可能有密钥，没有发回。请到 Codex 查看。",
                "The answer may contain a credential, so it was not sent. Read it in Codex.",
            ),
            Source::Dot => lang.pick(
                "回复里可能有密钥，没有发回。请在 Dot 里查看。",
                "The reply may contain a credential, so it was not sent. Read it in Dot.",
            ),
        }
    }

    /// Nothing readable was left once decoration was removed.
    fn empty(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Source::Codex => lang.pick(
                "回答里没有文字。请到 Codex 查看。",
                "The answer had no text. Check it in Codex.",
            ),
            Source::Dot => lang.pick(
                "回复里没有文字。请在 Dot 里查看。",
                "The reply had no text. Check it in Dot.",
            ),
        }
    }

    fn shortened(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Source::Codex => lang.pick(
                "（后面还有内容，请到 Codex 查看全文。）",
                "(Shortened. Read the full answer in Codex.)",
            ),
            Source::Dot => lang.pick(
                "（后面还有内容，请在 Dot 里查看全文。）",
                "(Shortened. Read the full reply in Dot.)",
            ),
        }
    }
}

/// The body of a finished answer or a Dot reply.
pub(in crate::gateway) fn answer_body(lang: PhoneLanguage, raw: &str, source: Source) -> String {
    let Some(plain) = phone_text(raw) else {
        return source.withheld(lang).to_owned();
    };
    if plain.trim().is_empty() {
        return source.empty(lang).to_owned();
    }
    let (short, cut) = shorten(&plain, MAX_ANSWER_CHARS);
    if cut {
        format!("{short}\n\n{}", source.shortened(lang))
    } else {
        short
    }
}

/// A short, single-paragraph excerpt (Dot topics, previews): screened,
/// decoration removed, lines joined, cut at `max` characters with "…".
/// `None` if the text must be withheld or is empty.
pub(in crate::gateway) fn excerpt(raw: &str, max: usize) -> Option<String> {
    let joined = phone_text(raw)?
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if joined.is_empty() {
        return None;
    }
    let (short, cut) = shorten(&joined, max);
    Some(if cut { format!("{short}…") } else { short })
}

/// The whole original is screened before anything else, and the formatted
/// result again, since removing decoration can join pieces back together.
fn phone_text(raw: &str) -> Option<String> {
    redaction::screened(&plain_text(&redaction::screened(raw)?))
}

/// Removes Markdown decoration outside fenced code; collapses blank runs.
pub(in crate::gateway) fn plain_text(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut in_code = false;
    for raw in text.replace("\r\n", "\n").lines() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            // The fence itself goes; the code keeps its own lines, set off
            // by blank lines.
            in_code = !in_code;
            out.push(String::new());
            continue;
        }
        if in_code {
            out.push(raw.trim_end().to_owned());
            continue;
        }
        if let Some(line) = prose_line(raw.trim_end()) {
            out.push(line);
        }
    }
    collapse_blank_lines(&out)
}

/// One prose line, or `None` for pure decoration (rules, table borders).
fn prose_line(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if is_rule(trimmed) {
        return None;
    }
    if trimmed.starts_with('|') && trimmed.ends_with('|') && trimmed.len() > 1 {
        let cells: Vec<&str> = trimmed[1..trimmed.len() - 1]
            .split('|')
            .map(str::trim)
            .collect();
        if cells
            .iter()
            .all(|c| !c.is_empty() && c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')))
        {
            return None;
        }
        return Some(strip_inline(
            &cells
                .into_iter()
                .filter(|c| !c.is_empty())
                .collect::<Vec<_>>()
                .join(" · "),
        ));
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let mut body = trimmed;
    let heading = body.trim_start_matches('#');
    if heading.len() < body.len() && body.len() - heading.len() <= 6 && heading.starts_with(' ') {
        body = heading.trim_start();
    }
    while let Some(rest) = quote_marker(body) {
        body = rest;
    }
    let body = match body.strip_prefix("* ") {
        Some(rest) => format!("- {rest}"),
        None => body.to_owned(),
    };
    Some(format!("{indent}{}", strip_inline(&body)))
}

/// The text after a quote marker: "> " or a bare ">". A ">" that reads as
/// a comparison (">= 95%", ">0", "> 30 秒") is not a marker.
fn quote_marker(line: &str) -> Option<&str> {
    let rest = line.strip_prefix('>')?;
    if rest.is_empty() {
        return Some(rest);
    }
    let after = rest.strip_prefix(' ')?.trim_start();
    let comparison = after.starts_with(|c: char| {
        c.is_ascii_digit() || matches!(c, '=' | '<' | '>' | '-' | '+' | '.')
    });
    (!comparison).then_some(after)
}

fn is_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|c| c == '-')
            || compact.chars().all(|c| c == '*')
            || compact.chars().all(|c| c == '_'))
}

/// Removes `**bold**` and `[text](link)` outside inline code. A `**` that
/// touches an ASCII letter or digit on the outside (as in `2**10`) is kept.
fn strip_inline(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for (i, part) in line.split('`').enumerate() {
        if i > 0 {
            out.push('`');
        }
        if i % 2 == 1 {
            out.push_str(part);
        } else {
            out.push_str(&strip_links(&strip_bold(part)));
        }
    }
    out
}

fn strip_bold(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let marks: Vec<usize> = (0..chars.len().saturating_sub(1))
        .filter(|&i| chars[i] == '*' && chars[i + 1] == '*')
        .collect();
    let mut drop = vec![false; chars.len()];
    let mut open: Option<usize> = None;
    for &i in &marks {
        if i > 0 && drop[i - 1] {
            continue;
        }
        let before = i.checked_sub(1).map(|j| chars[j]);
        let after = chars.get(i + 2).copied();
        match open {
            None if before.is_none_or(|c| !c.is_ascii_alphanumeric())
                && after.is_some_and(|c| !c.is_whitespace() && c != '*') =>
            {
                open = Some(i)
            }
            Some(o)
                if before.is_some_and(|c| !c.is_whitespace())
                    && after.is_none_or(|c| !c.is_ascii_alphanumeric()) =>
            {
                for k in [o, o + 1, i, i + 1] {
                    drop[k] = true;
                }
                open = None;
            }
            _ => {}
        }
    }
    chars
        .iter()
        .zip(drop)
        .filter(|(_, d)| !d)
        .map(|(c, _)| c)
        .collect()
}

/// `[text](target)` becomes `text`, or `text (url)` for a plain public web
/// address (already screened). Only a closed label directly followed by
/// `(target)` is a link; other brackets stay as written. One pass.
fn strip_links(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match link_at(after) {
            Some((label, target, used)) => {
                out.push_str(label);
                if public_url(target) {
                    out.push_str(" (");
                    out.push_str(target);
                    out.push(')');
                }
                rest = &after[used..];
            }
            None => {
                out.push('[');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// After a `[`: the label, the target and the bytes used, if this is
/// `label](target)` with a non-empty label and no nested brackets or
/// spaces in the target. Scans stop at the first character that rules a
/// link out, so unmatched brackets cost linear time overall.
fn link_at(after: &str) -> Option<(&str, &str, usize)> {
    let close = after.find([']', '[', '\n'])?;
    if close == 0 || !after[close..].starts_with("](") {
        return None;
    }
    let target_start = close + 2;
    let target_len =
        after[target_start..].find(|c: char| c == ')' || c == '(' || c.is_whitespace())?;
    let end = target_start + target_len;
    after[end..]
        .starts_with(')')
        .then(|| (&after[..close], &after[target_start..end], end + 1))
}

/// An https address without query or fragment, which carries no token.
fn public_url(target: &str) -> bool {
    target.starts_with("https://") && !target.contains(['?', '#', '@'])
}

fn collapse_blank_lines(lines: &[String]) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in lines {
        if line.trim().is_empty() {
            blank = !out.is_empty();
            continue;
        }
        if blank {
            out.push_str("\n\n");
        } else if !out.is_empty() {
            out.push('\n');
        }
        blank = false;
        out.push_str(line);
    }
    out
}

/// Cuts at most `max` characters, preferring the last line break, then the
/// last space, and never inside a run of ASCII letters or digits.
pub(in crate::gateway) fn shorten(text: &str, max: usize) -> (String, bool) {
    let Some((limit, _)) = text.char_indices().nth(max) else {
        return (text.to_owned(), false);
    };
    let head = &text[..limit];
    let floor = head.len() * 2 / 3;
    let cut = head
        .rfind('\n')
        .filter(|&i| i >= floor)
        .or_else(|| head.rfind(char::is_whitespace).filter(|&i| i >= floor))
        .unwrap_or_else(|| word_boundary(head));
    (head[..cut].trim_end().to_owned(), true)
}

fn word_boundary(head: &str) -> usize {
    let mut cut = head.len();
    while let Some(c) = head[..cut].chars().next_back() {
        if !c.is_ascii_alphanumeric() {
            break;
        }
        cut -= c.len_utf8();
    }
    if cut == 0 {
        head.len()
    } else {
        cut
    }
}
