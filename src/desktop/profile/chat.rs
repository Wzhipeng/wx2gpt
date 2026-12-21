//! What the default chat may do, chosen on this Mac only.
//!
//! The choice belongs to one binding and is saved with it, so unpairing
//! clears it. A binding saved before 0.9.3 has no choice and acts as read
//! only until the owner picks a level once; nothing widens it on its own
//! (migration, auto-start, a missing or unknown value). Phone commands
//! never change it.
//!
//! Every change starts a new period (`chat_since_ms`): messages written
//! before it never run in a chat that may use tools.

use serde::{Deserialize, Serialize};

use crate::codex::ToolPolicy;

/// Alias of the default chat when it may use tools. It is not a valid grant
/// alias, so it can never collide with a shared chat or be typed after
/// `/use`; the read-only `safe` chat stays as it was.
pub const DEFAULT_ALIAS: &str = "_default";

/// The four levels, most capable first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatMode {
    /// Commands and files anywhere this macOS user can reach.
    Mac,
    /// Codex's own local settings; approvals are never given from WeChat.
    FollowCodex,
    /// Writes in the chat's private folder and temporary folders. Reads are
    /// not confined.
    Workspace,
    /// The text-only safe chat.
    ReadOnly,
}

impl ChatMode {
    pub const ALL: [ChatMode; 4] = [
        ChatMode::Mac,
        ChatMode::FollowCodex,
        ChatMode::Workspace,
        ChatMode::ReadOnly,
    ];

    /// The level for someone pairing now.
    pub const NEW_PAIRING: ChatMode = ChatMode::Mac;

    /// The tool level, or none for the text-only chat.
    pub fn tools(self) -> Option<ToolPolicy> {
        match self {
            ChatMode::Mac => Some(ToolPolicy::Mac),
            ChatMode::FollowCodex => Some(ToolPolicy::FollowCodex),
            ChatMode::Workspace => Some(ToolPolicy::Workspace),
            ChatMode::ReadOnly => None,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(3)
    }

    /// The level at a choice index; anything else is read only.
    pub fn at(index: usize) -> ChatMode {
        Self::ALL.get(index).copied().unwrap_or(ChatMode::ReadOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_map_to_tools_and_fail_closed() {
        assert_eq!(ChatMode::Mac.tools(), Some(ToolPolicy::Mac));
        assert_eq!(ChatMode::Workspace.tools(), Some(ToolPolicy::Workspace));
        assert_eq!(ChatMode::FollowCodex.tools(), Some(ToolPolicy::FollowCodex));
        assert_eq!(ChatMode::ReadOnly.tools(), None);
        for m in ChatMode::ALL {
            assert_eq!(ChatMode::at(m.index()), m);
        }
        assert_eq!(ChatMode::at(9), ChatMode::ReadOnly);
        assert_eq!(ChatMode::NEW_PAIRING, ChatMode::Mac);
        assert!(!crate::gateway::config::valid_alias(DEFAULT_ALIAS));
        assert!(serde_json::from_str::<ChatMode>("\"root\"").is_err());
        assert_eq!(
            serde_json::to_string(&ChatMode::FollowCodex).unwrap(),
            "\"follow_codex\""
        );
    }
}
