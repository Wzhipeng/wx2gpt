//! The grant options in the picker: a phone nickname, how long access
//! lasts and how WeChat replies. Permanent and status + answer are the
//! defaults; a selection that cannot be read grants nothing.

use crate::desktop::macos::access::grant_options::phone_command;
use crate::desktop::macos::access::replies::level_name;
use crate::desktop::macos::localization::say;
use crate::desktop::macos::tr;
use crate::desktop::{self, Expiry, GrantOptions, ReplyLevel};
use crate::gateway::config;
use crate::platform;

/// The duration choices in menu order.
pub const DURATIONS: [Expiry; 4] = Expiry::ALL;

/// The menu index selected when a picker opens: permanent.
pub fn default_duration() -> usize {
    DURATIONS
        .iter()
        .position(|e| *e == Expiry::Never)
        .unwrap_or(0)
}

pub fn duration_title(expiry: Expiry) -> &'static str {
    match expiry {
        Expiry::Never => "Never expires",
        Expiry::Day => "1 day",
        Expiry::Week => "7 days",
        Expiry::Month => "30 days",
    }
}

/// The reply choices in control order: status + answer first, the
/// default. Changes and files are opted into later, per row.
pub const REPLY_LEVELS: [ReplyLevel; 2] = [ReplyLevel::Answer, ReplyLevel::Status];

/// The segment selected when a picker opens.
pub const DEFAULT_REPLY: usize = 0;

/// What the user filled in, read from the controls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub alias: String,
    pub nickname: String,
    /// Selected menu index, `None` if the control had no selection.
    pub duration: Option<usize>,
    /// Selected segment, `None` if none.
    pub reply: Option<usize>,
}

impl Draft {
    /// The grant options. Fails closed on an unreadable duration.
    pub fn options(&self) -> Result<GrantOptions, &'static str> {
        let label = Some(self.nickname.trim().to_owned()).filter(|l| !l.is_empty());
        if label.as_deref().is_some_and(|l| !desktop::valid_label(l)) {
            return Err("Use up to 16 plain characters for the nickname, without paths or IDs.");
        }
        Ok(GrantOptions {
            label,
            expires_ms: self.expiry()?.until(platform::now_ms()),
        })
    }

    /// The chosen duration; an unreadable menu is an error, never permanent.
    pub fn expiry(&self) -> Result<Expiry, &'static str> {
        self.duration
            .and_then(|i| DURATIONS.get(i).copied())
            .ok_or("Choose how long access lasts.")
    }

    /// Whether WeChat gets the answer. Fails closed to an error, never to
    /// either choice.
    pub fn text_replies(&self) -> Result<bool, &'static str> {
        self.reply
            .and_then(|i| REPLY_LEVELS.get(i))
            .map(|l| l.text_replies())
            .ok_or("Choose how WeChat replies.")
    }

    pub fn typed_alias(&self) -> Option<&str> {
        Some(self.alias.trim()).filter(|a| !a.is_empty())
    }
}

/// What a grant will be, checked and ready for the review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terms {
    pub alias: String,
    pub text_replies: bool,
    pub expiry: Expiry,
    pub options: GrantOptions,
}

impl Terms {
    /// Checks a draft. An empty alias takes `suggested`; any alias must be
    /// valid and not `taken`.
    pub fn read(draft: &Draft, suggested: &str, taken: &[&str]) -> Result<Terms, &'static str> {
        let alias = draft.typed_alias().unwrap_or(suggested).to_owned();
        if !config::valid_alias(&alias)
            || alias == desktop::SAFE_ALIAS
            || taken.contains(&alias.as_str())
        {
            return Err(
                "Use a unique alias that starts with a lowercase letter, or leave it empty.",
            );
        }
        Ok(Terms {
            alias,
            text_replies: draft.text_replies()?,
            expiry: draft.expiry()?,
            options: draft.options()?,
        })
    }

    /// The review facts, labeled: what to send on the phone, in its
    /// language, the nickname if one was given, how WeChat replies and the
    /// duration (always, permanent included). The command is exact, so it
    /// can be checked and copied.
    pub fn facts(&self, phone_english: bool) -> Vec<(String, String, bool)> {
        let name = self.options.label.as_deref().unwrap_or(&self.alias);
        let mut out = vec![(
            say("Command", "指令").to_owned(),
            phone_command(phone_english, name),
            true,
        )];
        if let Some(label) = &self.options.label {
            out.push((say("Nickname", "昵称").to_owned(), label.clone(), false));
        }
        out.push((
            say("Replies", "回复").to_owned(),
            reply_mode(self.text_replies).to_owned(),
            false,
        ));
        out.push((
            say("Lasts", "期限").to_owned(),
            tr(duration_title(self.expiry)).to_owned(),
            false,
        ));
        out
    }
}

/// How WeChat replies, in words.
pub fn reply_mode(text_replies: bool) -> &'static str {
    level_name(ReplyLevel::of(text_replies, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(duration: Option<usize>, reply: Option<usize>) -> Draft {
        Draft {
            alias: " ".into(),
            nickname: " 支付 ".into(),
            duration,
            reply,
        }
    }

    #[test]
    fn a_new_picker_grants_permanent_access_with_answers() {
        let d = draft(Some(default_duration()), Some(DEFAULT_REPLY));
        assert_eq!(DURATIONS[default_duration()], Expiry::Never);
        let options = d.options().unwrap();
        assert_eq!(options.expires_ms, None, "permanent saves no end");
        assert_eq!(options.label.as_deref(), Some("支付"));
        assert_eq!(d.text_replies(), Ok(true));
        assert_eq!(REPLY_LEVELS[DEFAULT_REPLY], ReplyLevel::Answer);
        assert!(
            !REPLY_LEVELS.contains(&ReplyLevel::AnswerAndFiles),
            "files stay a later opt-in"
        );
        assert_eq!(
            draft(Some(0), Some(1)).text_replies(),
            Ok(false),
            "status only"
        );
        assert_eq!(d.typed_alias(), None);
        assert_eq!(duration_title(Expiry::Never), "Never expires");
    }

    #[test]
    fn temporary_choices_end_on_time() {
        let now = platform::now_ms();
        for (i, days) in [(1, 1), (2, 7), (3, 30)] {
            let end = draft(Some(i), Some(0))
                .options()
                .unwrap()
                .expires_ms
                .unwrap();
            let expected = now + days * 24 * 3600 * 1000;
            assert!(end >= expected && end < expected + 60_000, "{i}");
        }
    }

    #[test]
    fn the_review_names_the_duration_even_when_permanent() {
        let terms = Terms::read(&draft(Some(0), Some(1)), "shop", &[]).unwrap();
        assert_eq!(terms.alias, "shop", "no alias typed: the automatic one");
        assert_eq!(terms.expiry, Expiry::Never);
        assert!(!terms.text_replies);
        let facts = terms.facts(false);
        let values: Vec<&str> = facts.iter().map(|(_, v, _)| v.as_str()).collect();
        assert!(
            values.contains(&tr(duration_title(Expiry::Never))),
            "{values:?}"
        );
        assert!(facts.contains(&(
            say("Command", "指令").to_owned(),
            "切到 支付".to_owned(),
            true
        )));
        assert!(values.contains(&"支付"), "the nickname is shown");
        let week = Terms::read(&draft(Some(2), Some(0)), "shop", &[]).unwrap();
        let values: Vec<String> = week.facts(true).into_iter().map(|(_, v, _)| v).collect();
        assert!(
            values.contains(&"switch to 支付".to_owned()),
            "the phone's language"
        );
        assert!(values.contains(&tr(duration_title(Expiry::Week)).to_owned()));
        assert!(values.contains(&reply_mode(true).to_owned()));
        assert!(week.text_replies);
    }

    #[test]
    fn aliases_must_be_free_and_valid() {
        let mut d = draft(Some(0), Some(0));
        assert!(Terms::read(&d, "shop", &["shop"]).is_err());
        assert!(Terms::read(&d, "safe", &[]).is_err());
        d.alias = "Web".into();
        assert!(Terms::read(&d, "shop", &[]).is_err());
        d.alias = " web ".into();
        assert_eq!(Terms::read(&d, "shop", &["shop"]).unwrap().alias, "web");
        assert!(Terms::read(&draft(None, Some(0)), "shop", &[]).is_err());
    }

    #[test]
    fn unreadable_controls_grant_nothing() {
        assert!(draft(None, Some(0)).options().is_err());
        assert!(draft(Some(4), Some(0)).options().is_err());
        assert!(draft(None, Some(0)).expiry().is_err());
        assert!(draft(Some(0), None).text_replies().is_err());
        assert!(draft(Some(0), Some(2)).text_replies().is_err());
        let mut bad = draft(Some(0), Some(0));
        bad.nickname = "/work/x".into();
        assert!(bad.options().is_err());
    }
}
