//! Text shared by the grant flows and the Conversations rows: the phone
//! command, the expiry note and short IDs.

use crate::platform;

use crate::desktop::macos::localization;

/// The last six characters of a Codex ID, shown only on this Mac so equal
/// names stay distinguishable from the list to the final confirmation.
pub(in crate::desktop::macos) fn id_tail(id: &str) -> String {
    let start = id.char_indices().rev().nth(5).map_or(0, |(i, _)| i);
    format!("…{}", &id[start..])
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

/// "Ends in 7 days" for temporary access; nothing for permanent access.
pub(in crate::desktop::macos) fn ends_note(expires_ms: Option<u64>) -> Option<String> {
    let days = expires_ms?
        .saturating_sub(platform::now_ms())
        .div_ceil(24 * 3600 * 1000);
    Some(if localization::english() {
        format!("Ends in {days} {}", if days == 1 { "day" } else { "days" })
    } else {
        format!("{days} 天后到期")
    })
}

#[cfg(test)]
mod tests {
    use super::id_tail;

    #[test]
    fn id_tails_are_short_and_safe_on_short_ids() {
        assert_eq!(id_tail("33333333-3333-4333-8333-333333abcdef"), "…abcdef");
        assert_eq!(id_tail("p1"), "…p1");
        assert_eq!(id_tail(""), "…");
    }
}
