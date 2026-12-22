//! Owner binding, authenticated iLink transport and message validation.

mod account;
pub mod checkpoint;
mod client;
pub mod hosts;
mod http;
mod inbound;
mod media;
pub(crate) use media::{image_content, Content, ReadError};
pub use media::{
    Attachment, Incoming, MediaKind, UploadError, Uploaded, MAX_BYTES as MAX_MEDIA_BYTES,
};
pub mod pairing;
#[cfg(test)]
mod tests;

pub use account::{binding_ok, load_account, token_ok, Account};
pub use client::{Client, Delivery, PollError};
pub use http::BASE as DEFAULT_BASE;
pub use inbound::{fresh, select_new, Inbound, MAX_INBOUND_TEXT};
