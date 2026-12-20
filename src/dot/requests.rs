use crate::platform::{self, lock};
use crate::wechat::Delivery;
use std::sync::Mutex;

pub const TTL_MS: u64 = 10 * 60 * 1000;
pub const MAX_TEXT: usize = 4000;
pub(super) const MAX_PENDING: usize = 4;

/// Delivers a Dot answer back to the WeChat context that asked.
pub trait Sink: Send + Sync {
    fn deliver(&self, context: &str, text: &str) -> Delivery;
}

struct Pending {
    id: String,
    text: String,
    context: String,
    created_ms: u64,
    fetched: bool,
}

impl Pending {
    fn expired(&self, now: u64) -> bool {
        now.checked_sub(self.created_ms)
            .is_none_or(|age| age >= TTL_MS)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplyError {
    Unknown,
    NotFetched,
}

/// In-memory request table. Nothing is persisted; a restart drops everything.
#[derive(Default)]
pub struct Hub {
    pending: Mutex<Vec<Pending>>,
}

impl Hub {
    pub fn new() -> Hub {
        Hub::default()
    }

    pub fn enqueue(&self, text: String, context: String, now: u64) -> Result<String, &'static str> {
        let mut p = lock(&self.pending);
        if p.len() >= MAX_PENDING {
            return Err("too many pending requests; try later.");
        }
        let id = platform::hex(&platform::random::<16>()?);
        p.push(Pending {
            id: id.clone(),
            text,
            context,
            created_ms: now,
            fetched: false,
        });
        Ok(id)
    }

    /// Oldest unexpired, not yet fetched request; marks it fetched.
    pub fn next(&self, now: u64) -> Option<(String, String)> {
        let mut p = lock(&self.pending);
        // The bounded list preserves arrival order even within one millisecond.
        let req = p.iter_mut().find(|r| !r.fetched && !r.expired(now))?;
        req.fetched = true;
        Some((req.id.clone(), req.text.clone()))
    }

    /// Consumes a fetched, unexpired request exactly once.
    pub fn take_for_reply(&self, id: &str, now: u64) -> Result<String, ReplyError> {
        let mut p = lock(&self.pending);
        let pos = p
            .iter()
            .position(|r| r.id == id && !r.expired(now))
            .ok_or(ReplyError::Unknown)?;
        if !p[pos].fetched {
            return Err(ReplyError::NotFetched);
        }
        Ok(p.remove(pos).context)
    }

    /// Removes expired requests, returning their contexts for a notice.
    pub fn expire(&self, now: u64) -> Vec<String> {
        lock(&self.pending)
            .extract_if(.., |r| r.expired(now))
            .map(|r| r.context)
            .collect()
    }
}
