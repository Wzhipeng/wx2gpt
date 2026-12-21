//! The one place that shapes WeChat text. Every phone message is a
//! [`Message`]: a first line naming the source and a human state, an
//! optional line right under it, then sections separated by a single blank
//! line and at most one next step. Plain text only: no banners, Markdown,
//! codes or raw identifiers.

mod answer;
mod outcome;
#[cfg(test)]
mod tests;

pub(super) use answer::{answer_body, excerpt, Source};
pub(super) use outcome::{NotSent, Outcome, Reply, StatusOnly, Unknown};

/// Interface language for phone replies. Independent of the Mac app's
/// language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PhoneLanguage {
    #[default]
    Chinese,
    English,
}

impl PhoneLanguage {
    pub(crate) fn pick<'a>(self, zh: &'a str, en: &'a str) -> &'a str {
        match self {
            PhoneLanguage::Chinese => zh,
            PhoneLanguage::English => en,
        }
    }

    /// Between a source and its state on the first line.
    pub(crate) fn state_gap(self) -> &'static str {
        self.pick("　", ": ")
    }

    /// A word the user can send back, or a label, quoted for this language.
    pub(super) fn quote(self, text: &str) -> String {
        match self {
            PhoneLanguage::Chinese => format!("「{text}」"),
            PhoneLanguage::English => format!("\"{text}\""),
        }
    }

    /// Two spaces after a list number, as in "1  商城 · 支付异常".
    pub(super) fn numbered(self, n: usize, text: &str) -> String {
        format!("{n}  {text}")
    }
}

/// One phone message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Message {
    head: String,
    lines: Vec<String>,
    sections: Vec<String>,
    next: Option<String>,
}

impl Message {
    /// A first line on its own, e.g. "没有发送" or "切换会话".
    pub fn head(head: impl Into<String>) -> Message {
        Message {
            head: head.into(),
            ..Message::default()
        }
    }

    /// "商城 · 支付异常　已完成".
    pub fn status(lang: PhoneLanguage, source: &str, state: &str) -> Message {
        Message::head(format!("{source}{}{state}", lang.state_gap()))
    }

    /// A short line right under the first one.
    pub fn line(mut self, line: impl Into<String>) -> Message {
        let line = line.into();
        if !line.is_empty() {
            self.lines.push(line);
        }
        self
    }

    /// A block after a blank line: an answer, a list or a note.
    pub fn section(mut self, section: impl Into<String>) -> Message {
        let section = section.into();
        if !section.trim().is_empty() {
            self.sections.push(section);
        }
        self
    }

    pub fn section_opt(self, section: Option<String>) -> Message {
        match section {
            Some(s) => self.section(s),
            None => self,
        }
    }

    /// The single useful next step, last. A later call replaces it.
    pub fn next(mut self, next: impl Into<String>) -> Message {
        let next = next.into();
        self.next = (!next.is_empty()).then_some(next);
        self
    }

    pub fn render(&self) -> String {
        let mut out = self.head.clone();
        for line in &self.lines {
            out.push('\n');
            out.push_str(line);
        }
        for block in self.sections.iter().chain(self.next.iter()) {
            out.push_str("\n\n");
            out.push_str(block.trim_end());
        }
        out
    }
}

/// A numbered list, one item per line.
pub(super) fn numbered_list<'a>(
    lang: PhoneLanguage,
    items: impl IntoIterator<Item = (usize, &'a str)>,
) -> String {
    items
        .into_iter()
        .map(|(n, text)| lang.numbered(n, text))
        .collect::<Vec<_>>()
        .join("\n")
}
