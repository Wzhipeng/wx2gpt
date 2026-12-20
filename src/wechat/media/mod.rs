//! Outbound iLink media. Only the bot API receives account authorization.
//! The separate CDN request carries a single encrypted object and its upload ticket.

#[cfg(test)]
mod tests;
mod upload;

use super::{Client, Delivery};
use serde_json::{json, Value};

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
    AudioFile,
    Voice { duration_ms: u32 },
}

impl MediaKind {
    // UploadMediaType and MessageItemType are different enumerations.
    fn upload_type(self) -> u8 {
        match self {
            Self::Image => 1,
            Self::Video => 2,
            Self::AudioFile => 3,
            Self::Voice { .. } => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::AudioFile => "mp3",
            Self::Voice { .. } => "voice",
        }
    }
}

pub struct Attachment {
    kind: MediaKind,
    bytes: Vec<u8>,
}

impl Attachment {
    pub fn load(extension: &str, bytes: Vec<u8>) -> Result<Self, &'static str> {
        if bytes.is_empty() || bytes.len() > MAX_BYTES {
            return Err("media must be between 1 byte and 16 MiB");
        }
        let kind = match extension {
            "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => MediaKind::Image,
            "jpg" | "jpeg" if bytes.starts_with(&[0xff, 0xd8, 0xff]) => MediaKind::Image,
            "mp4"
                if bytes.len() >= 16
                    && &bytes[4..8] == b"ftyp"
                    && matches!(
                        &bytes[8..12],
                        b"isom" | b"iso2" | b"mp41" | b"mp42" | b"avc1" | b"iso5" | b"iso6"
                    ) =>
            {
                MediaKind::Video
            }
            "mp3"
                if bytes.starts_with(b"ID3")
                    || (bytes.len() > 3 && bytes[0] == 0xff && bytes[1] & 0xe6 == 0xe2) =>
            {
                MediaKind::AudioFile
            }
            "silk" => MediaKind::Voice {
                duration_ms: silk_duration(&bytes)
                    .ok_or("expected 20 ms Tencent SILK frames, at most 60 seconds")?,
            },
            _ => return Err("unsupported file type or unexpected header"),
        };
        Ok(Self { kind, bytes })
    }

    pub fn kind(&self) -> MediaKind {
        self.kind
    }

    fn message(&self, media: Value, encrypted_size: usize) -> Value {
        match self.kind {
            MediaKind::Image => {
                json!({"type":2,"image_item":{"media": media,"mid_size":encrypted_size}})
            }
            MediaKind::Video => {
                json!({"type":5,"video_item":{"media": media,"video_size":encrypted_size}})
            }
            MediaKind::AudioFile => {
                json!({"type":4,"file_item":{"media": media,"file_name":"wx2gpt-audio.mp3","len":self.bytes.len().to_string()}})
            }
            MediaKind::Voice { duration_ms } => json!({"type":3,"voice_item":{
                "media":media,"encode_type":6,"bits_per_sample":16,"sample_rate":24000,"playtime":duration_ms
            }}),
        }
    }
}

// Tencent SILK v3 has a length-prefixed stream and no sample-rate field.
// This sender accepts only the 24 kHz, 20 ms profile specified in the guide.
fn silk_duration(bytes: &[u8]) -> Option<u32> {
    let mut rest = bytes.strip_prefix(b"\x02#!SILK_V3")?;
    let mut frames = 0;
    while !rest.is_empty() {
        let size = u16::from_le_bytes(rest.get(..2)?.try_into().ok()?) as usize;
        if size == 0 || size > 1250 || frames >= 3000 {
            return None;
        }
        rest = rest.get(2 + size..)?;
        frames += 1;
    }
    (frames > 0).then_some(frames * 20)
}

impl Client {
    pub fn send_media(
        &self,
        context: &str,
        attachment: &Attachment,
    ) -> Result<Delivery, &'static str> {
        if context.trim().is_empty() {
            return Err("a fresh message context is required");
        }
        let (media, encrypted_size) = self.upload(attachment)?;
        Ok(self.send_item(context, attachment.message(media, encrypted_size)))
    }
}
