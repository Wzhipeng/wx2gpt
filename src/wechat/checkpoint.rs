//! Durable gateway state (`DIR/state.json`): account-bound cursor and
//! message-claim hashes only. No text, context tokens or credentials.

use std::collections::HashSet;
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
    claimed: HashSet<String>,
}

impl CheckpointStore {
    /// Loads state for this binding, or starts from the given cursor if none exists.
    pub fn open(
        dir: &Path,
        bot: &str,
        owner: &str,
        initial_cursor: &str,
    ) -> Result<CheckpointStore, &'static str> {
        private_fs::check_private_dir(dir)?;
        let tag = owner_tag(bot, owner);
        let file = match private_fs::read_private_opt(&dir.join(STATE_NAME), MAX_STATE)? {
            Some(bytes) => {
                let mut f: StateFile =
                    serde_json::from_slice(&bytes).map_err(|_| "state.json is invalid")?;
                if f.claims.len() > MAX_CLAIMS || !f.claims.iter().all(|c| valid_hash(&c.h)) {
                    return Err("state.json is invalid");
                }
                // Version 1 recorded only the bot. Bind it to the current owner
                // on the next successful commit without discarding any claims.
                match f.version {
                    1 if f.account == account_tag(bot) => {
                        f.account = tag;
                        f.version = 2;
                    }
                    2 if f.account == tag => {}
                    1 | 2 => return Err("state.json belongs to a different WeChat binding"),
                    _ => return Err("unsupported state.json version"),
                }
                f
            }
            None => StateFile {
                version: 2,
                account: tag,
                cursor: initial_cursor.to_owned(),
                claims: Vec::new(),
            },
        };
        let claimed: HashSet<_> = file.claims.iter().map(|c| c.h.clone()).collect();
        if claimed.len() != file.claims.len() {
            return Err("duplicate claim in state.json");
        }
        Ok(CheckpointStore {
            claimed,
            dir: dir.to_owned(),
            file,
        })
    }

    pub fn cursor(&self) -> &str {
        &self.file.cursor
    }

    pub fn is_claimed(&self, key: &str) -> bool {
        self.claimed.contains(key)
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
        if keys.len() > MAX_CLAIMS || !keys.iter().all(|k| valid_hash(k)) {
            return Err("invalid claim batch");
        }
        let mut next = self.file.clone();
        next.claims
            .retain(|c| now.saturating_sub(c.t) <= CLAIM_TTL_MS);
        let mut batch = HashSet::new();
        for k in keys {
            if !self.claimed.contains(k) && batch.insert(k) {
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
        if !keys.is_empty() || next.claims.len() != self.file.claims.len() {
            self.claimed = next.claims.iter().map(|c| c.h.clone()).collect();
        }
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

        let mut s = CheckpointStore::open(&t.0, "bot-im-bot", "owner", "c0").unwrap();
        assert_eq!(s.cursor(), "c0");
        assert!(!s.is_claimed(&key));
        s.commit(std::slice::from_ref(&key), Some("c1"), 1_000)
            .unwrap();

        let s = CheckpointStore::open(&t.0, "bot-im-bot", "owner", "ignored").unwrap();
        assert!(s.is_claimed(&key));
        assert_eq!(s.cursor(), "c1");
        assert!(CheckpointStore::open(&t.0, "other-im-bot", "owner", "c0").is_err());

        let raw =
            String::from_utf8(private_fs::read_private(&t.0.join(STATE_NAME), 1 << 20).unwrap())
                .unwrap();
        assert!(!raw.contains("bot-im-bot"));
    }

    #[test]
    fn claims_expire_and_are_bounded() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "owner", "c").unwrap();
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
        let mut s = CheckpointStore::open(&t.0, "new-im-bot", "owner", "").unwrap();
        assert_eq!(s.cursor(), "");
        let key = message_key("new-im-bot", 5);
        s.commit(std::slice::from_ref(&key), None, 1_000).unwrap();
        let s = CheckpointStore::open(&t.0, "new-im-bot", "owner", "").unwrap();
        assert_eq!(s.cursor(), "");
        assert!(s.is_claimed(&key));
        assert_ne!(owner_tag("b", "o1"), owner_tag("b", "o2"));
        assert_ne!(owner_tag("b1", "o"), owner_tag("b2", "o"));
    }

    #[test]
    fn live_claims_are_never_evicted() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "owner", "c").unwrap();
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
        let reopened = CheckpointStore::open(&t.0, "b", "owner", "x").unwrap();
        assert!(reopened.is_claimed(&first[0]) && !reopened.is_claimed(&extra[0]));

        // Once the old claims are past the freshness window they can be evicted.
        let later = now + inbound::FRESH_WINDOW_MS + inbound::FUTURE_SKEW_MS + 1;
        assert_eq!(s.room(later), MAX_CLAIMS);
        s.commit(&extra, None, later).unwrap();
        assert!(s.is_claimed(&extra[0]) && !s.is_claimed(&first[0]));
        assert_eq!(s.file.claims.len(), MAX_CLAIMS);
    }

    #[test]
    fn legacy_cursor_and_claims_survive_owner_binding_upgrade() {
        let t = TempDir::new();
        let key = message_key("b", 1);
        let legacy = StateFile {
            version: 1,
            account: account_tag("b"),
            cursor: "before".to_owned(),
            claims: vec![Claim {
                h: key.clone(),
                t: 10,
            }],
        };
        let old = serde_json::to_vec(&legacy).unwrap();
        private_fs::write_private_atomic(&t.0, STATE_NAME, &old).unwrap();
        let mut s = CheckpointStore::open(&t.0, "b", "owner", "").unwrap();
        assert!(s.is_claimed(&key));
        assert_eq!(s.cursor(), "before");
        assert_eq!(std::fs::read(t.0.join(STATE_NAME)).unwrap(), old);
        s.commit(&[key.clone(), key.clone()], Some("next"), 15)
            .unwrap();
        let s = CheckpointStore::open(&t.0, "b", "owner", "").unwrap();
        assert_eq!(s.file.claims.len(), 1);
        assert!(s.is_claimed(&key));
        assert_eq!(s.cursor(), "next");
        assert!(CheckpointStore::open(&t.0, "b", "someone_else", "").is_err());
    }

    #[test]
    fn failed_write_preserves_index_and_rejects_unsafe_paths() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "owner", "initial").unwrap();
        let key = message_key("b", 1);
        let state = t.0.join(STATE_NAME);
        let other = t.0.join("other");
        std::fs::write(&other, b"untouched").unwrap();
        std::os::unix::fs::symlink(&other, &state).unwrap();
        assert!(s
            .commit(std::slice::from_ref(&key), Some("next"), 1)
            .is_err());
        assert_eq!(std::fs::read(other).unwrap(), b"untouched");
        assert!(!s.is_claimed(&key));
        assert_eq!(s.cursor(), "initial");
        std::fs::remove_file(state).unwrap();
        s.commit(std::slice::from_ref(&key), Some("next"), 2)
            .unwrap();
        assert!(s.is_claimed(&key));
    }

    #[test]
    fn malformed_and_duplicate_claims_are_rejected() {
        let t = TempDir::new();
        let mut s = CheckpointStore::open(&t.0, "b", "owner", "").unwrap();
        assert!(s.commit(&["bad".into()], Some("next"), 1).is_err());
        assert_eq!(s.cursor(), "");
        let claim = Claim {
            h: message_key("b", 5),
            t: 1,
        };
        s.file.claims = vec![claim.clone(), claim];
        private_fs::write_private_atomic(&t.0, STATE_NAME, &serde_json::to_vec(&s.file).unwrap())
            .unwrap();
        assert!(CheckpointStore::open(&t.0, "b", "owner", "").is_err());
    }
}
