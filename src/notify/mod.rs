//! Opt-in local notifications: any process running as this macOS user can
//! pipe one short, filtered text to the paired owner's WeChat with
//! `wx2gpt notify --stdin`. Off by default and reset by every new pairing.
//!
//! - Input comes from stdin only. There is no address, URL, file or command
//!   input, and no way to pick a recipient: the worker sends to its single
//!   paired owner.
//! - The CLI talks to the running worker over an owner-only Unix socket in
//!   the private desktop directory. There is no network listener.
//! - The worker re-filters every text, rechecks the opt-in and binding, then
//!   applies quiet hours (alerts pass), duplicate coalescing and the hourly
//!   cap before one send without a reply context. Sends are never retried.
//! - Notifications never reach Codex or Dot and do not change phone routing
//!   or timers.

pub mod cli;
pub mod fields;
pub mod limits;
pub mod message;
mod screen;
pub mod service;
#[cfg(test)]
mod tests;

pub use limits::Policy;
pub use service::{serve, Gate, Service};
