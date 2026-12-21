//! Dot's cloud access: the bundled official `tunnel-client`, started by
//! wx2gpt with a Tunnel ID and a restricted runtime key the user created in
//! their own OpenAI workspace. wx2gpt never signs in anywhere, never asks
//! for an admin key and never learns more than the helper's health report.

#[cfg(target_os = "macos")]
pub mod connector;
#[cfg(target_os = "macos")]
pub mod health;
#[cfg(target_os = "macos")]
pub mod helper;
pub mod input;
#[cfg(target_os = "macos")]
pub mod process;
#[cfg(target_os = "macos")]
pub mod supervise;

#[cfg(target_os = "macos")]
pub use connector::{Connector, Halt, Phase, Wanted};
#[cfg(target_os = "macos")]
pub use health::Cloud;
pub use input::{KeyProblem, RuntimeKey, TunnelId};
