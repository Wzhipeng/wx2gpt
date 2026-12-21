//! Profile, worker supervision and native menu bar app.
mod keychain;
#[cfg(target_os = "macos")]
mod macos;
mod profile;
pub mod worker;

pub use keychain::Secrets;
#[cfg(target_os = "macos")]
pub use keychain::{DotKeychain, Keychain};
#[cfg(target_os = "macos")]
pub use macos::run;
pub use profile::{
    valid_label, Expiry, GrantOptions, NewProject, NotifyGate, NotifyPolicy, Profile, ProfileStore,
    MAX_GRANTS, MAX_PROJECT_GRANTS, SAFE_ALIAS,
};
