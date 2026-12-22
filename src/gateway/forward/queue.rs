//! A bounded FIFO for each conversation. A pending request is assigned a
//! task number before the phone is told it was accepted by wx2gpt.
use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::{Job, NotSent, RequestFiles, Via};

const MAX_CHATS: usize = 4;
const MAX_WAITING: usize = 4;

pub(super) struct Pending {
    pub(super) task: u64,
    pub(super) via: Via,
    pub(super) job: Job,
    pub(super) ready: Receiver<Result<RequestFiles, NotSent>>,
    pub(super) queued_at: Instant,
    pub(super) last_notice: Instant,
}

#[derive(Default)]
pub(in crate::gateway) struct Queue(HashMap<String, VecDeque<Pending>>);

impl Queue {
    // Position 0 reserves a new worker. Once a worker is active, the
    // first waiting request is position 1, including when it's preparing.
    pub(super) fn position(&self, key: &str) -> Result<usize, NotSent> {
        match self.0.get(key) {
            Some(waiting) if waiting.len() >= MAX_WAITING => Err(NotSent::QueueFull),
            Some(waiting) => Ok(waiting.len() + 1),
            None if self.0.len() >= MAX_CHATS => Err(NotSent::TooMany),
            None => Ok(0),
        }
    }

    pub(super) fn push(&mut self, key: &str, pending: Pending) {
        self.0.entry(key.to_owned()).or_default().push_back(pending);
    }

    pub(super) fn next(&mut self, key: &str) -> Option<Pending> {
        if let Some(job) = self.0.get_mut(key)?.pop_front() {
            return Some(job);
        }
        self.0.remove(key);
        None
    }

    pub(super) fn due(&mut self, now: Instant, interval: Duration) -> Vec<(u64, String, u64)> {
        let mut updates = Vec::new();
        for job in self.0.values_mut().flatten() {
            if now.saturating_duration_since(job.last_notice) >= interval {
                job.last_notice = now;
                updates.push((
                    job.task,
                    job.job.context.clone(),
                    now.saturating_duration_since(job.queued_at).as_secs() / 60,
                ));
            }
        }
        updates
    }
}
