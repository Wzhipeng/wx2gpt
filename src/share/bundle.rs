use crate::platform::private_fs;
use crate::redaction;
use crate::wechat::{Attachment, Client, Delivery, MAX_MEDIA_BYTES};
use std::path::Path;

const MAX_ITEMS: usize = 5;
const MAX_TOTAL: usize = 24 * 1024 * 1024;
pub(super) struct Bundle {
    pub items: Vec<Item>,
}

pub(super) enum Item {
    Text(String),
    Media(Attachment),
}

impl Bundle {
    /// Validate the entire bundle before opening any account or network client.
    pub fn read(files: &[&str]) -> Result<Self, &'static str> {
        if files.is_empty() || files.len() > MAX_ITEMS {
            return Err("provide 1 to 5 private files");
        }
        let mut items = Vec::new();
        let mut room = MAX_TOTAL;
        for &file in files {
            let path = Path::new(file);
            let ext = path
                .extension()
                .and_then(|v| v.to_str())
                .ok_or("missing file type")?
                .to_ascii_lowercase();
            let limit = if ext == "txt" { 8192 } else { MAX_MEDIA_BYTES };
            let bytes = private_fs::read_private(path, room.min(limit) as u64)?;
            room -= bytes.len();
            let item = if ext == "txt" {
                let body = std::str::from_utf8(&bytes)
                    .map_err(|_| "expected UTF-8 text")?
                    .trim();
                if body.is_empty()
                    || body.chars().count() > redaction::MAX_REPLY_CHARS
                    || body.contains('\0')
                {
                    return Err("text must have 1 to 1500 characters");
                }
                let safe = redaction::reply(body);
                if safe == redaction::WITHHELD || safe.trim().is_empty() {
                    return Err("text blocked by the privacy filter");
                }
                Item::Text(safe)
            } else {
                Item::Media(Attachment::load(&ext, bytes)?)
            };
            items.push(item);
        }
        Ok(Self { items })
    }
}

impl Item {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Media(media) => media.kind().label(),
        }
    }

    pub fn send(&self, client: &Client, context: &str) -> Result<Delivery, &'static str> {
        match self {
            Self::Text(s) => Ok(client.send(context, s)),
            Self::Media(media) => client.send_media(context, media),
        }
    }
}
