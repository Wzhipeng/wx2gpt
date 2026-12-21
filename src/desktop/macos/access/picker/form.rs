//! The grant options in the picker: a phone nickname, how long access
//! lasts and what WeChat receives. Permanent and status-only are the
//! defaults; a selection that cannot be read grants nothing.

use crate::desktop::macos::tr;
use crate::desktop::{self, Expiry, GrantOptions};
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

/// The reply choices in control order: status only first.
pub const REPLY_TITLES: [&str; 2] = ["Status only", "Filtered text"];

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

    /// Whether WeChat receives filtered text. Fails closed to an error, never
    /// to the wider choice.
    pub fn text_replies(&self) -> Result<bool, &'static str> {
        match self.reply {
            Some(0) => Ok(false),
            Some(1) => Ok(true),
            _ => Err("Choose what WeChat receives."),
        }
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

    /// The review lines: alias, reply mode, duration (always, permanent
    /// included) and the nickname if one was given.
    pub fn summary(&self) -> String {
        let mode = if self.text_replies {
            "Filtered text replies"
        } else {
            "Status only"
        };
        let mut out = format!(
            "/use {}  ·  {}\n{} {}",
            self.alias,
            tr(mode),
            tr("Access lasts:"),
            tr(duration_title(self.expiry))
        );
        if let Some(label) = &self.options.label {
            out.push_str(&format!("\n{} {label}", tr("Nickname")));
        }
        out
    }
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
    fn a_new_picker_grants_permanent_status_only_access() {
        let d = draft(Some(default_duration()), Some(0));
        assert_eq!(DURATIONS[default_duration()], Expiry::Never);
        let options = d.options().unwrap();
        assert_eq!(options.expires_ms, None, "permanent saves no end");
        assert_eq!(options.label.as_deref(), Some("支付"));
        assert_eq!(d.text_replies(), Ok(false));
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
        let terms = Terms::read(&draft(Some(0), Some(0)), "shop", &[]).unwrap();
        assert_eq!(terms.alias, "shop", "no alias typed: the automatic one");
        assert_eq!(terms.expiry, Expiry::Never);
        assert!(!terms.text_replies);
        let summary = terms.summary();
        assert!(
            summary.contains(tr(duration_title(Expiry::Never))),
            "{summary}"
        );
        assert!(summary.contains("/use shop"));
        let week = Terms::read(&draft(Some(2), Some(1)), "shop", &[]).unwrap();
        assert!(week.summary().contains(tr(duration_title(Expiry::Week))));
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
