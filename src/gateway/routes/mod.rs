//! Codex requests per destination: existing desktop conversations (queued),
//! the managed read-only chat, and conversations in granted projects.

mod existing;
mod managed;
mod project;

#[cfg(test)]
pub(super) use managed::{check_control, ControlError};
