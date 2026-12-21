//! Profile, worker supervision and native menu bar app.
pub mod dot_setup;
mod keychain;
#[cfg(target_os = "macos")]
mod macos;
mod profile;
pub mod tunnel;
pub mod worker;

pub use keychain::Secrets;
#[cfg(target_os = "macos")]
pub use keychain::{DotKeychain, Keychain, TunnelKeychain};
#[cfg(target_os = "macos")]
pub use macos::run;
#[cfg(test)]
pub use profile::BindingMeta;
pub use profile::{
    valid_label, ChatMode, DotCloud, Expiry, Grant, GrantOptions, NewProject, NotifyGate,
    NotifyPolicy, Profile, ProfileStore, ProjectGrant, ReplyLevel, MAX_GRANTS, MAX_PROJECT_GRANTS,
    SAFE_ALIAS,
};
