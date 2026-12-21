//! OS primitives shared by the gateway, desktop app and transports.

pub mod child_process;
mod identifiers;
pub mod ipc;
pub mod lifeline;
pub mod local_time;
pub mod private_fs;
pub use identifiers::{approval_code, canonical_uuid, ct_eq, hex, random, turn_code, uuid_v4};

use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Locks a mutex, recovering the data if a previous holder panicked.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
