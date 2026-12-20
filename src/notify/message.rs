//! Validation and formatting of one local notification. Fails closed: input
//! that looks like it could carry a credential, link, path or identifier is
//! refused instead of partially redacted. The patterns are best effort; they
//! lower the risk of a monitor leaking something, they cannot rule it out.

use crate::redaction;

/// Raw bytes accepted on stdin. Larger input is refused, not truncated.
pub const MAX_INPUT: usize = 4096;
/// Lines shown on the phone, including the title line and a final "…"
/// line when longer input was cut.
pub const MAX_LINES: usize = 8;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_LINE_CHARS: usize = 160;
pub const MAX_SOURCE_CHARS: usize = 24;
pub const PREFIX: &str = "[notification]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    Empty,
    TooLarge,
    Encoding,
    Control,
    Hidden,
    Sensitive,
    BadSource,
}

impl Reject {
    /// Stable wire and log code. Never includes any input.
    pub fn code(self) -> &'static str {
        match self {
            Reject::Empty => "empty",
            Reject::TooLarge => "too_large",
            Reject::Encoding => "encoding",
            Reject::Control => "control",
            Reject::Hidden => "hidden",
            Reject::Sensitive => "sensitive",
            Reject::BadSource => "bad_source",
        }
    }

    pub fn from_code(code: &str) -> Option<Reject> {
        [
            Reject::Empty,
            Reject::TooLarge,
            Reject::Encoding,
            Reject::Control,
            Reject::Hidden,
            Reject::Sensitive,
            Reject::BadSource,
        ]
        .into_iter()
        .find(|r| r.code() == code)
    }

    pub fn message(self) -> &'static str {
        match self {
            Reject::Empty => "nothing to send: stdin was empty",
            Reject::TooLarge => "input is larger than 4 KiB",
            Reject::Encoding => "input is not UTF-8 text",
            Reject::Control => "input contains control characters or escape sequences",
            Reject::Hidden => "input contains invisible or direction-changing characters",
            Reject::Sensitive => {
                "refused: input may contain a credential, link, path or identifier"
            }
            Reject::BadSource => {
                "--source must be a short plain label such as Backup (letters, digits, space, - _ .)"
            }
        }
    }
}

/// A notification ready to send. Never logged or persisted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub lines: usize,
}

/// Emoji presentation selectors, as in "⚠️". Removed before screening.
fn presentation(c: char) -> bool {
    matches!(c, '\u{FE0E}' | '\u{FE0F}')
}

/// Zero-width, bidi, soft hyphen, word joiners, other variation selectors
/// and tag characters.
fn hidden(c: char) -> bool {
    matches!(c,
        '\u{00AD}'
        | '\u{034F}'
        | '\u{061C}'
        | '\u{115F}'..='\u{1160}'
        | '\u{17B4}'..='\u{17B5}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}'
        | '\u{3164}'
        | '\u{FE00}'..='\u{FE0D}'
        | '\u{FEFF}'
        | '\u{FFF9}'..='\u{FFFB}'
        | '\u{E0000}'..='\u{E007F}')
}

/// Links, webhook hosts, mail-like identifiers and anything the reply
/// redactor would mask.
fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    redaction::high_risk(text)
        || redaction::needs_masking(text)
        || lower.contains("://")
        || lower.contains("hooks.slack")
        || lower.contains("www.")
        || lower.split_whitespace().any(|word| {
            word.split_once('@')
                .is_some_and(|(user, host)| !user.is_empty() && host.contains('.'))
        })
}

/// Common CJK ideographs, so Chinese labels such as 备份 work.
fn han(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}')
}

/// A short plain label, e.g. `Backup`, `Slack` or `备份`: ASCII letters and
/// digits, Han characters, single spaces and `- _ .`, starting with a letter.
pub fn source_ok(source: &str) -> bool {
    let n = source.chars().count();
    (1..=MAX_SOURCE_CHARS).contains(&n)
        && source.starts_with(|c: char| c.is_ascii_alphabetic() || han(c))
        && !source.ends_with(' ')
        && !source.contains("  ")
        && source
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || han(c) || matches!(c, ' ' | '-' | '_' | '.'))
        && !sensitive(source)
}

fn clip(line: &str, max: usize) -> String {
    match line.char_indices().nth(max) {
        None => line.to_owned(),
        Some((i, _)) => format!("{}…", line[..i].trim_end()),
    }
}

/// Checks the raw input and source, then builds the phone text:
/// `[notification] Source: title` (title cut at 80 characters) and up to
/// seven more lines of at most 160 characters. Longer input keeps six of
/// them and ends with a "…" line, so the result never exceeds eight lines.
pub fn prepare(source: Option<&str>, raw: &[u8]) -> Result<Notice, Reject> {
    if source.is_some_and(|s| !source_ok(s)) {
        return Err(Reject::BadSource);
    }
    if raw.len() > MAX_INPUT {
        return Err(Reject::TooLarge);
    }
    let text = std::str::from_utf8(raw).map_err(|_| Reject::Encoding)?;
    let text: String = text
        .replace("\r\n", "\n")
        .chars()
        .filter(|c| !presentation(*c))
        .map(|c| {
            if matches!(c, '\u{2028}' | '\u{2029}') {
                '\n'
            } else {
                c
            }
        })
        .collect();
    if text.chars().any(hidden) {
        return Err(Reject::Hidden);
    }
    if text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
    {
        return Err(Reject::Control);
    }
    let text = text.replace('\t', " ");
    if sensitive(&text) {
        return Err(Reject::Sensitive);
    }
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim_end) {
        let blank = line.trim().is_empty();
        if blank && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(if blank { "" } else { line });
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let Some((title, rest)) = lines.split_first() else {
        return Err(Reject::Empty);
    };
    let mut out = match source {
        Some(source) => format!("{PREFIX} {source}: {}", clip(title.trim(), MAX_TITLE_CHARS)),
        None => format!("{PREFIX} {}", clip(title.trim(), MAX_TITLE_CHARS)),
    };
    let cut = rest.len() >= MAX_LINES;
    let keep = if cut { MAX_LINES - 2 } else { rest.len() };
    for line in &rest[..keep] {
        out.push('\n');
        out.push_str(&clip(line, MAX_LINE_CHARS));
    }
    if cut {
        out.push_str("\n…");
    }
    let shown = 1 + keep + usize::from(cut);
    // Defense in depth: the final text must still pass the filter.
    if sensitive(&out) {
        return Err(Reject::Sensitive);
    }
    Ok(Notice {
        text: out,
        lines: shown,
    })
}
