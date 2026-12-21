//! Validation and formatting of one local notification. Fails closed: input
//! that looks like it could carry a credential, link, path or identifier is
//! refused instead of partially redacted. The patterns are best effort; they
//! lower the risk of a monitor leaking something, they cannot rule it out.

use crate::gateway::copy::{Message, PhoneLanguage};
use crate::redaction;

/// Raw bytes accepted on stdin. Larger input is refused, not truncated.
pub const MAX_INPUT: usize = 4096;
/// Lines shown on the phone, including the title line and a final "…"
/// line when longer input was cut.
pub const MAX_LINES: usize = 8;
pub const MAX_TITLE_CHARS: usize = 80;
pub const MAX_LINE_CHARS: usize = 160;
pub const MAX_SOURCE_CHARS: usize = 24;

/// How much a notification matters. Only alerts pass quiet hours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Info,
    Alert,
    Recovered,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Info, Kind::Alert, Kind::Recovered];

    pub fn code(self) -> &'static str {
        match self {
            Kind::Info => "info",
            Kind::Alert => "alert",
            Kind::Recovered => "recovered",
        }
    }

    pub fn from_code(code: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.code() == code)
    }

    /// The state word on the first line. Task results never use these, so
    /// a notification never reads like a Codex answer.
    pub fn word(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Kind::Info => lang.pick("通知", "notice"),
            Kind::Alert => lang.pick("告警", "alert"),
            Kind::Recovered => lang.pick("已恢复", "recovered"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reject {
    Empty,
    TooLarge,
    Encoding,
    Control,
    Hidden,
    Sensitive,
    BadSource,
    /// `--fields` input that is not exactly the template.
    Fields,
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
            Reject::Fields => "fields",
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
            Reject::Fields,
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
            Reject::Fields => {
                "--fields takes only service=, severity= (info|warning|error|critical), code= and count= lines"
            }
        }
    }
}

/// A checked notification body. Never logged or persisted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub source: Option<String>,
    /// The title first; a final "…" line when longer input was cut.
    pub body: Vec<String>,
}

impl Notice {
    pub fn lines(&self) -> usize {
        self.body.len()
    }

    /// The phone text: "备份　告警", a blank line, then the body, and a
    /// count of suppressed repeats if there were any.
    pub fn render(&self, kind: Kind, lang: PhoneLanguage, repeats: u32) -> String {
        let source = self
            .source
            .as_deref()
            .unwrap_or(lang.pick("本机", "This Mac"));
        let msg = Message::status(lang, source, kind.word(lang)).section(self.body.join("\n"));
        let msg = if repeats > 0 {
            msg.section(match lang {
                PhoneLanguage::Chinese => format!("（同样的通知之前又出现了 {repeats} 次）"),
                PhoneLanguage::English => format!("(The same notice came {repeats} more times.)"),
            })
        } else {
            msg
        };
        msg.render()
    }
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

/// Links, webhook hosts, mail-like identifiers, anything the reply
/// redactor would mask, and the stricter notification rules in `screen`.
fn sensitive(text: &str) -> bool {
    let lower = text.to_lowercase();
    redaction::high_risk(text)
        || redaction::needs_masking(text)
        || super::screen::risky(text)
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

/// Checks the raw input and source, then keeps the title (cut at 80
/// characters) and up to seven more lines of at most 160 characters.
/// Longer input keeps six of them and ends with a "…" line, so the body
/// never exceeds eight lines.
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
    let mut body = vec![clip(title.trim(), MAX_TITLE_CHARS)];
    let cut = rest.len() >= MAX_LINES;
    let keep = if cut { MAX_LINES - 2 } else { rest.len() };
    body.extend(rest[..keep].iter().map(|line| clip(line, MAX_LINE_CHARS)));
    if cut {
        body.push("…".to_owned());
    }
    // Defense in depth: the kept text must still pass the filter.
    if sensitive(&body.join("\n")) {
        return Err(Reject::Sensitive);
    }
    Ok(Notice {
        source: source.map(str::to_owned),
        body,
    })
}
