use crate::platform::{self, lock};
use crate::wechat::Delivery;
use std::collections::HashMap;
use std::sync::Mutex;

pub const TTL_MS: u64 = 10 * 60 * 1000;
pub const MAX_TEXT: usize = 4000;
pub(super) const MAX_PENDING: usize = 4;

/// Delivers a Dot answer back to the WeChat context that asked.
pub trait Sink: Send + Sync {
    fn deliver(&self, context: &str, text: &str) -> Delivery;
}

struct Pending {
    text: String,
    context: String,
    created_ms: u64,
    fetched: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplyError {
    Unknown,
    NotFetched,
}

/// In-memory request table. Nothing is persisted; a restart drops everything.
#[derive(Default)]
pub struct Hub {
    pending: Mutex<HashMap<String, Pending>>,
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
        p.insert(
            id.clone(),
            Pending {
                text,
                context,
                created_ms: now,
                fetched: false,
            },
        );
        Ok(id)
    }

    /// Oldest unexpired, not yet fetched request; marks it fetched.
    pub fn next(&self, now: u64) -> Option<(String, String)> {
        let mut p = lock(&self.pending);
        let (id, req) = p
            .iter_mut()
            .filter(|(_, r)| !r.fetched && now < r.created_ms + TTL_MS)
            .min_by_key(|(_, r)| r.created_ms)?;
        req.fetched = true;
        Some((id.clone(), req.text.clone()))
    }

    /// Consumes a fetched, unexpired request exactly once.
    pub fn take_for_reply(&self, id: &str, now: u64) -> Result<String, ReplyError> {
        let mut p = lock(&self.pending);
        match p.get(id) {
            None => return Err(ReplyError::Unknown),
            Some(r) if now >= r.created_ms + TTL_MS => return Err(ReplyError::Unknown),
            Some(r) if !r.fetched => return Err(ReplyError::NotFetched),
            Some(_) => {}
        }
        p.remove(id).map(|r| r.context).ok_or(ReplyError::Unknown)
    }

    /// Removes expired requests, returning their contexts for a notice.
    pub fn expire(&self, now: u64) -> Vec<String> {
        let mut p = lock(&self.pending);
        let expired: Vec<String> = p
            .iter()
            .filter(|(_, r)| now >= r.created_ms + TTL_MS)
            .map(|(id, _)| id.clone())
            .collect();
        expired
            .into_iter()
            .filter_map(|id| p.remove(&id).map(|r| r.context))
            .collect()
    }
}
