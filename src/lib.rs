//! Gateway from a paired WeChat account to local Codex conversations.

mod cli;
pub mod codex;
mod desktop;
mod dot;
mod gateway;
mod notify;
pub mod platform;
mod redaction;
mod share;
pub mod wechat;

pub use cli::run;

/// Routing target state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Dot,
    Idle,
    Running,
    Unavailable,
}

/// Routing decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    SendDot,
    StartTurn,
    Queue,
    Steer,
    Reject,
}

/// Decide how to route `text` for the given `target`.
pub fn route(target: Target, text: &str) -> Action {
    let text = text.trim();
    if text.is_empty() || target == Target::Unavailable {
        return Action::Reject;
    }

    if text.starts_with('/') {
        return if is_steer(text) && target == Target::Running {
            Action::Steer
        } else {
            Action::Reject
        };
    }

    match target {
        Target::Dot => Action::SendDot,
        Target::Idle => Action::StartTurn,
        Target::Running => Action::Queue,
        Target::Unavailable => Action::Reject,
    }
}

/// True only for exact `/steer`, then whitespace, then a nonblank payload.
fn is_steer(text: &str) -> bool {
    match text.strip_prefix("/steer") {
        Some(rest) => rest.starts_with(char::is_whitespace) && !rest.trim().is_empty(),
        None => false,
    }
}
