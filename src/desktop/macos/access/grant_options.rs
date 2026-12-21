//! The optional part of a grant dialog: a short phone nickname and how long
//! the grant lasts. Shared by conversation and project grants.

use objc2::rc::Retained;
use objc2_app_kit::{NSAccessibility, NSPopUpButton, NSTextField, NSView};

use crate::desktop::{self, Expiry, GrantOptions};
use crate::platform;

use crate::desktop::macos::{localization, ns, tr, window::rect};

/// Height the row needs below the reply-mode checkbox.
pub(in crate::desktop::macos) const ROW_HEIGHT: f64 = 32.;

fn expiry_title(expiry: Expiry) -> &'static str {
    match expiry {
        Expiry::Never => "Access does not end",
        Expiry::Day => "Access ends after 1 day",
        Expiry::Week => "Access ends after 7 days",
        Expiry::Month => "Access ends after 30 days",
    }
}

pub(in crate::desktop::macos) struct OptionFields {
    nickname: Retained<NSTextField>,
    expiry: Retained<NSPopUpButton>,
}

impl OptionFields {
    /// A nickname field and an expiry menu side by side at `y`.
    pub fn new(mtm: objc2::MainThreadMarker, y: f64) -> OptionFields {
        let nickname = NSTextField::new(mtm);
        nickname.setFrame(rect(0., y, 220., 24.));
        let hint = ns("Phone nickname, e.g. 支付 (optional)");
        nickname.setPlaceholderString(Some(&hint));
        nickname.setAccessibilityLabel(Some(&hint));
        let expiry = NSPopUpButton::initWithFrame_pullsDown(
            mtm.alloc(),
            rect(228., y - 2., 235., 28.),
            false,
        );
        for choice in Expiry::ALL {
            expiry.addItemWithTitle(&ns(expiry_title(choice)));
        }
        expiry.setAccessibilityLabel(Some(&ns("When access ends")));
        OptionFields { nickname, expiry }
    }

    pub fn add_to(&self, view: &NSView) {
        view.addSubview(&self.nickname);
        view.addSubview(&self.expiry);
    }

    /// The chosen options, or why the nickname cannot be used.
    pub fn read(&self) -> Result<GrantOptions, &'static str> {
        let typed = self.nickname.stringValue().to_string();
        let label = Some(typed.trim().to_owned()).filter(|l| !l.is_empty());
        if label.as_deref().is_some_and(|l| !desktop::valid_label(l)) {
            return Err("Use up to 16 plain characters for the nickname, without paths or IDs.");
        }
        let chosen = usize::try_from(self.expiry.indexOfSelectedItem())
            .ok()
            .and_then(|i| Expiry::ALL.get(i).copied())
            .unwrap_or_default();
        Ok(GrantOptions {
            label,
            expires_ms: chosen.until(platform::now_ms()),
        })
    }
}

/// What to send on the phone to switch to a shared conversation, in the
/// phone's language. The nickname is the name people say; the alias is only
/// for `/use`.
pub(in crate::desktop::macos) fn phone_command(phone_english: bool, name: &str) -> String {
    if phone_english {
        format!("switch to {name}")
    } else {
        format!("切到 {name}")
    }
}

/// "Nickname 支付  ·  Ends in 7 days", or `None` when neither is set. Used in
/// the review step and on the Conversations rows.
pub(in crate::desktop::macos) fn grant_note(
    label: Option<&str>,
    expires_ms: Option<u64>,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(label) = label {
        parts.push(format!("{} {label}", tr("Nickname")));
    }
    if let Some(end) = expires_ms {
        let days = end
            .saturating_sub(platform::now_ms())
            .div_ceil(24 * 3600 * 1000);
        parts.push(if localization::english() {
            format!("Ends in {days} {}", if days == 1 { "day" } else { "days" })
        } else {
            format!("{days} 天后到期")
        });
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}
