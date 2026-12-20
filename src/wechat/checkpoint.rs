//! Durable gateway state (`DIR/state.json`): account-bound cursor and
//! message-claim hashes only. No text, context tokens or credentials.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::inbound;
use crate::platform::{self, private_fs};

pub const STATE_NAME: &str = "state.json";
const MAX_STATE: u64 = 4 << 20;
pub const CLAIM_TTL_MS: u64 = 6 * 3600 * 1000;
pub const MAX_CLAIMS: usize = 4096;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StateFile {
    version: u32,
    account: String,
    cursor: String,
    claims: Vec<Claim>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Claim {
    h: String,
    t: u64,
}

fn digest(domain: &str, parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(domain.as_bytes());
    for p in parts {
        h.update([0u8]);
        h.update(p.as_bytes());
    }
    platform::hex(&h.finalize()[..16])
}

/// Opaque tag for a WeChat binding (used for state binding and lock names).
pub fn account_tag(bot: &str) -> String {
    digest("wx2gpt-account-v1", &[bot])
}

/// Opaque tag for one bot + owner pair. Desktop grants are bound to it so a
/// new owner never inherits another owner's project grants.
pub fn owner_tag(bot: &str, owner: &str) -> String {
    digest("wx2gpt-owner-v1", &[bot, owner])
}

/// Dedup key for one inbound message.
pub fn message_key(bot: &str, message_id: u64) -> String {
    digest("wx2gpt-message-v1", &[bot, &message_id.to_string()])
}

fn valid_hash(h: &str) -> bool {
    h.len() == 32
        && h.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub struct CheckpointStore {
    dir: PathBuf,
    file: StateFile,
}

impl CheckpointStore {
    /// Loads state for this binding, or starts from the given cursor if none exists.
    pub fn open(
        dir: &Path,
        bot: &str,
        initial_cursor: &str,
    ) -> Result<CheckpointStore, &'static str> {
        let tag = account_tag(bot);
        let file = match private_fs::read_private_opt(&dir.join(STATE_NAME), MAX_STATE)? {
            Some(bytes) => {
                let f: StateFile =
                    serde_json::from_slice(&bytes).map_err(|_| "state.json is invalid")?;
                // An empty cursor is valid: a freshly paired binding starts from "".
                if f.version != 1 || !f.claims.iter().all(|c| valid_hash(&c.h)) {
                    return Err("state.json is invalid");
                }
                if f.account != tag {
                    return Err("state.json belongs to a different WeChat binding");
                }
                f
            }
            None => StateFile {
                version: 1,
                account: tag,
                cursor: initial_cursor.to_owned(),
                claims: Vec::new(),
            },
        };
        Ok(CheckpointStore {
            dir: dir.to_owned(),
            file,
        })
    }

    pub fn cursor(&self) -> &str {
        &self.file.cursor
    }

    pub fn is_claimed(&self, key: &str) -> bool {
        self.file.claims.iter().any(|c| c.h == key)
    }

    /// Claims that can still protect against a replay are never evicted.
    fn live(c: &Claim, now: u64) -> bool {
        now.saturating_sub(c.t) <= inbound::FRESH_WINDOW_MS.saturating_add(inbound::FUTURE_SKEW_MS)
    }

    /// How many new claims fit without evicting a live one.
    pub fn room(&self, now: u64) -> usize {
        let live = self
            .file
            .claims
            .iter()
            .filter(|c| Self::live(c, now))
            .count();
        MAX_CLAIMS.saturating_sub(live)
    }

    /// Durably records new claims together with the next cursor in one atomic
    /// write. In-memory state only changes if the write succeeded. Fails
    /// closed if the claims would not fit or the file would exceed its limit.
    pub fn commit(
        &mut self,
        keys: &[String],
        cursor: Option<&str>,
        now: u64,
    ) -> Result<(), &'static str> {
        let mut next = self.file.clone();
        next.claims
            .retain(|c| now.saturating_sub(c.t) <= CLAIM_TTL_MS);
        for k in keys {
            if !next.claims.iter().any(|c| c.h == *k) {
                next.claims.push(Claim {
                    h: k.clone(),
                    t: now,
                });
            }
        }
        if next.claims.len() > MAX_CLAIMS {
            // Evict only stale claims, oldest first (claims are in insertion order).
            let mut excess = next.claims.len() - MAX_CLAIMS;
            next.claims.retain(|c| {
                if excess > 0 && !Self::live(c, now) {
                    excess -= 1;
                    false
                } else {
                    true
                }
            });
            if excess > 0 {
                return Err("dedup capacity exceeded");
            }
        }
        if let Some(c) = cursor.filter(|c| !c.trim().is_empty()) {
            next.cursor = c.to_owned();
        }
        let bytes = serde_json::to_vec(&next).map_err(|_| "state encode failed")?;
        if bytes.len() as u64 > MAX_STATE {
            return Err("state would exceed its size limit");
        }
        private_fs::write_private_atomic(&self.dir, STATE_NAME, &bytes)?;
        self.file = next;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::private_fs::testdir::TempDir;

    #[test]
    fn claims_survive_restart_and_bind_to_account() {
        let t = TempDir::new();
        let key = message_key("bot-im-bot", 42);
        assert_ne!(key, message_key("bot-im-bot", 43));
        assert_ne!(key, message_key("other-im-bot", 42));

        let mut s = CheckpointStore::open(&t.0, "bot-im-bot", "c0").unwrap();
        assert_eq!(s.cursor(), "c0");
        assert!(!s.is_claimed(&key));
        s.commit(std::slice::from_ref(&key), Some("c1"), 1_000)
            .unwrap();

        let s = CheckpointStore::open(&t.0, "bot-im-bot", "ignored").unwrap();
        assert!(s.is_claimed(&key));
        assert_eq!(s.cursor(), "c1");
        assert!(CheckpointStore::open(&t.0, "other-im-bot", "c0").is_err());

        let raw =
            String::from_utf8(private_fs::read_private(&t.0.join(STATE_NAME), 1 << 20).unwrap())
                .unwrap();
        assert!(!raw.contains("bot-im-bot"));
    }

    #[test]
    fn claims_expire_and_are_bounded() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "c").unwrap();
        let old = message_key("b", 1);
        s.commit(std::slice::from_ref(&old), None, 0).unwrap();
        s.commit(&[message_key("b", 2)], Some(" "), CLAIM_TTL_MS + 1)
            .unwrap();
        assert!(!s.is_claimed(&old));
        assert_eq!(s.cursor(), "c");
    }

    #[test]
    fn empty_cursor_restart_keeps_claims() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "new-im-bot", "").unwrap();
        assert_eq!(s.cursor(), "");
        let key = message_key("new-im-bot", 5);
        s.commit(std::slice::from_ref(&key), None, 1_000).unwrap();
        let s = CheckpointStore::open(&t.0, "new-im-bot", "").unwrap();
        assert_eq!(s.cursor(), "");
        assert!(s.is_claimed(&key));
        assert_ne!(owner_tag("b", "o1"), owner_tag("b", "o2"));
        assert_ne!(owner_tag("b1", "o"), owner_tag("b2", "o"));
    }

    #[test]
    fn live_claims_are_never_evicted() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "c").unwrap();
        let now = 10_000_000;
        assert_eq!(s.room(now), MAX_CLAIMS);
        let first: Vec<String> = (0..MAX_CLAIMS as u64)
            .map(|i| message_key("b", i + 1))
            .collect();
        s.commit(&first, None, now).unwrap();
        assert_eq!(s.room(now), 0);

        // Over capacity while everything is live: rejected, state unchanged.
        let extra = vec![message_key("b", 999_999)];
        assert!(s.commit(&extra, Some("c2"), now + 1).is_err());
        assert!(!s.is_claimed(&extra[0]) && s.cursor() == "c");
        assert!(s.is_claimed(&first[0]));
        let reopened = CheckpointStore::open(&t.0, "b", "x").unwrap();
        assert!(reopened.is_claimed(&first[0]) && !reopened.is_claimed(&extra[0]));

        // Once the old claims are past the freshness window they can be evicted.
        let later = now + inbound::FRESH_WINDOW_MS + inbound::FUTURE_SKEW_MS + 1;
        assert_eq!(s.room(later), MAX_CLAIMS);
        s.commit(&extra, None, later).unwrap();
        assert!(s.is_claimed(&extra[0]) && !s.is_claimed(&first[0]));
        assert_eq!(s.file.claims.len(), MAX_CLAIMS);
    }
}
