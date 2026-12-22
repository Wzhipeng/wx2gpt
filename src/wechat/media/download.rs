//! Download only an owner-confirmed attachment. CDN requests never carry
//! bot headers. A file name supplies at most a safe extension.
use aes::Aes128;
use base64::{engine::general_purpose::STANDARD, Engine};
use cipher::{block_padding::Pkcs7, BlockDecrypt, KeyInit};
use reqwest::Url;
use serde_json::Value;
use std::{io::Read, time::Duration};

const ENDPOINT: &str = "https://novac2c.cdn.weixin.qq.com/c2c/download";
const IMAGE: usize = 4 << 20;

#[derive(Clone, PartialEq, Eq)]
pub enum Incoming {
    Voice(Option<String>),
    Photo(Ticket),
    File(Ticket, Option<String>),
    Unsupported,
}
impl std::fmt::Debug for Incoming {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Incoming(redacted)")
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket {
    url: Url,
    key: [u8; 16],
}

fn hex(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 || !s.is_ascii() {
        return None;
    }
    let mut key = [0; 16];
    for (i, b) in key.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(key)
}
fn ticket(data: &Value) -> Option<Ticket> {
    let media = &data["media"];
    let url = if let Some(raw) = media["full_url"].as_str().filter(|s| !s.is_empty()) {
        if raw.len() > 8192
            || raw.split_once('?')?.0 != ENDPOINT
            || raw.chars().any(char::is_control)
        {
            return None;
        }
        let url = Url::parse(raw).ok()?;
        if url.fragment().is_some() || url.query()?.is_empty() {
            return None;
        }
        url
    } else {
        let param = media["encrypt_query_param"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 8192)?;
        let mut url = Url::parse(ENDPOINT).ok()?;
        url.query_pairs_mut()
            .append_pair("encrypted_query_param", param);
        url
    };
    let key = if let Some(k) = data["aeskey"].as_str().filter(|k| !k.is_empty()) {
        hex(k)?
    } else {
        let raw = STANDARD
            .decode(media["aes_key"].as_str().filter(|s| s.len() <= 64)?)
            .ok()?;
        if raw.len() == 16 {
            raw.try_into().ok()?
        } else {
            hex(std::str::from_utf8(&raw).ok()?)?
        }
    };
    Some(Ticket { url, key })
}

impl Incoming {
    pub(in crate::wechat) fn parse(kind: u64, data: &Value) -> Self {
        match kind {
            3 => Self::Voice(
                data["text"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.chars().count() <= 500)
                    .map(String::from),
            ),
            2 => ticket(data).map_or(Self::Unsupported, Self::Photo),
            4 => ticket(data).map_or(Self::Unsupported, |ticket| {
                Self::File(ticket, extension(data["file_name"].as_str()))
            }),
            5 => ticket(data).map_or(Self::Unsupported, |ticket| {
                Self::File(ticket, Some("mp4".to_owned()))
            }),
            _ => Self::Unsupported,
        }
    }

    pub(crate) fn download(self) -> Result<Content, ReadError> {
        match self {
            Self::Photo(ticket) => image(&fetch(ticket, IMAGE)?).ok_or(ReadError::InvalidImage),
            Self::File(ticket, extension) => Ok(Content::File {
                extension,
                bytes: fetch(ticket, super::MAX_BYTES)?,
            }),
            _ => Err(ReadError::Unavailable),
        }
    }
}

fn extension(name: Option<&str>) -> Option<String> {
    let (_, ext) = name?.rsplit_once('.')?;
    (!ext.is_empty() && ext.len() <= 12 && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| ext.to_ascii_lowercase())
}

fn fetch(ticket: Ticket, limit: usize) -> Result<Vec<u8>, ReadError> {
    let response = super::super::http::hardened_http()
        .map_err(|_| ReadError::Unavailable)?
        .get(ticket.url)
        .timeout(Duration::from_secs(25))
        .send()
        .map_err(|_| ReadError::Unavailable)?;
    if response.status() != 200 {
        return Err(ReadError::Unavailable);
    }
    let max = (limit + 16) as u64;
    if response.content_length().is_some_and(|len| len > max) {
        return Err(ReadError::TooLarge);
    }
    let mut bytes = Vec::new();
    response
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ReadError::Unavailable)?;
    if bytes.len() > max as usize {
        return Err(ReadError::TooLarge);
    }
    decrypt(&ticket.key, &bytes, limit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadError {
    Unavailable,
    TooLarge,
    InvalidImage,
}

pub(crate) enum Content {
    Image(String),
    File {
        bytes: Vec<u8>,
        extension: Option<String>,
    },
}

fn decrypt(key: &[u8; 16], encrypted: &[u8], limit: usize) -> Result<Vec<u8>, ReadError> {
    let bytes = Aes128::new(key.into())
        .decrypt_padded_vec::<Pkcs7>(encrypted)
        .map_err(|_| ReadError::Unavailable)?;
    if bytes.len() > limit {
        return Err(ReadError::TooLarge);
    }
    if bytes.is_empty() {
        return Err(ReadError::Unavailable);
    }
    Ok(bytes)
}

pub(crate) fn image(bytes: &[u8]) -> Option<Content> {
    if bytes.len() > IMAGE {
        return None;
    }
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        "jpeg"
    } else {
        return None;
    };
    Some(Content::Image(format!(
        "data:image/{mime};base64,{}",
        STANDARD.encode(bytes)
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn accepts_wire_formats_and_rejects_untrusted_urls() {
        for k in [STANDARD.encode([1; 16]), STANDARD.encode("01".repeat(16))] {
            let mut obj = json!({"media":{"aes_key":k,"encrypt_query_param":"a&b"}});
            let t = ticket(&obj).unwrap();
            assert_eq!(t.key, [1; 16]);
            assert_eq!(t.url.query(), Some("encrypted_query_param=a%26b"));
            for bad in [
                "https://localhost/download?a",
                "https://novac2c.cdn.weixin.qq.com/c2c/other?a",
                "https://novac2c.cdn.weixin.qq.com/c2c/download?q#fragment",
            ] {
                obj["media"]["full_url"] = json!(bad);
                assert!(ticket(&obj).is_none())
            }
        }
    }
    #[test]
    fn files_of_any_type_use_the_same_bounded_download() {
        for (name, expected) in [
            ("Report.DOCX", Some("docx")),
            ("/tmp/report.pdf", Some("pdf")),
            ("name.unknown", Some("unknown")),
            ("no-extension", None),
            ("path.zip/elsewhere", None),
            ("name.脚本", None),
        ] {
            let data = json!({"file_name":name,"media":{"aes_key":STANDARD.encode([1; 16]),"encrypt_query_param":"ticket"}});
            let Incoming::File(_, ext) = Incoming::parse(4, &data) else {
                panic!("a valid file ticket was rejected");
            };
            assert_eq!(ext.as_deref(), expected);
        }
        let key = [42; 16];
        let original = b"\x00\xff or any original bytes";
        let enc = super::super::upload::encrypt(&key, original);
        assert_eq!(decrypt(&key, &enc, original.len()), Ok(original.to_vec()));
        assert_eq!(decrypt(&key, &enc, 2), Err(ReadError::TooLarge));
        assert!(decrypt(&key, b"corrupt", IMAGE).is_err());
        assert!(image(b"message").is_none());
        assert!(
            matches!(image(b"\xff\xd8\xffphoto"),Some(Content::Image(s)) if s.starts_with("data:image/jpeg;base64,"))
        );
    }
}
