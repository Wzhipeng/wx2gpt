//! Local opt-in Dot bridge.
//!
//! The running gateway keeps `/dot` requests in memory only and serves them
//! over an owner-only Unix socket in the private config directory.
//! `wx2gpt dot-mcp DIR` is a stdio MCP server exposing exactly two tools,
//! `wx_next` and `wx_reply`. It has no recipient or route parameters and no
//! access to Codex. This is a local integration surface only: a hosted Dot
//! still needs its own authenticated transport and event subscription before
//! anything is delivered automatically.

pub mod events;
mod mcp;
mod requests;
mod socket;
#[cfg(test)]
mod tests;

pub use mcp::mcp_main;
pub use requests::{Hub, Sink};
pub use socket::serve;
