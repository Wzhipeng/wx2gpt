//! Profile, worker supervision and native menu bar app.
mod keychain;
#[cfg(target_os = "macos")]
mod macos;
mod profile;
pub mod worker;

#[cfg(target_os = "macos")]
pub use keychain::Keychain;
#[cfg(target_os = "macos")]
pub use macos::run;
pub use profile::{Profile, ProfileStore, MAX_GRANTS, SAFE_ALIAS};
