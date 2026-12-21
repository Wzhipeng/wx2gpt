//! The Add chat and Share project picker: a searchable result list and the
//! grant options in one panel.

mod form;
mod model;
mod panel;

pub(in crate::desktop::macos) use form::{reply_mode, Terms};
pub(in crate::desktop::macos) use model::Choice;
pub(in crate::desktop::macos) use panel::{Request, Reviewed};
