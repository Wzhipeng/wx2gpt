//! Receive only owner-confirmed images or small UTF-8 documents. CDN requests
//! never carry bot headers. The untrusted file name is not a local path.
use aes::Aes128;
use base64::{engine::general_purpose::STANDARD, Engine};
use cipher::{block_padding::Pkcs7, BlockDecrypt, KeyInit};
use reqwest::Url;
use serde_json::Value;
use std::{io::Read, time::Duration};

const ENDPOINT: &str = "https://novac2c.cdn.weixin.qq.com/c2c/download";
const IMAGE: usize = 4 << 20;
const TEXT: usize = 32 << 10;
#[derive(Clone, PartialEq, Eq)]
pub enum Incoming {
    Voice(Option<String>),
    Photo(Ticket),
    Document(Ticket),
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
            4 => {
                let ext = data["file_name"]
                    .as_str()
                    .and_then(|s| s.rsplit_once('.'))
                    .map(|(_, e)| e.to_ascii_lowercase())
                    .unwrap_or_default();
                match ext.as_str() {
                    "png" | "jpg" | "jpeg" => ticket(data).map_or(Self::Unsupported, Self::Photo),
                    "md" | "txt" | "csv" | "json" | "log" => {
                        ticket(data).map_or(Self::Unsupported, Self::Document)
                    }
                    _ => Self::Unsupported,
                }
            }
            _ => Self::Unsupported,
        }
    }

    pub(crate) fn download(&self) -> Option<Content> {
        let (ticket, limit) = match self {
            Self::Photo(t) => (t, IMAGE),
            Self::Document(t) => (t, TEXT),
            _ => return None,
        };
        let response = super::super::http::hardened_http()
            .ok()?
            .get(ticket.url.clone())
            .timeout(Duration::from_secs(25))
            .send()
            .ok()?;
        let max = (limit + 16) as u64;
        if response.status() != 200 || response.content_length().is_some_and(|len| len > max) {
            return None;
        }
        let mut bytes = Vec::new();
        response.take(max + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() > max as usize {
            return None;
        }
        decode(&ticket.key, &bytes, limit)
    }
}
pub(crate) enum Content {
    Image(String),
    Text(String),
}

fn decode(key: &[u8; 16], encrypted: &[u8], limit: usize) -> Option<Content> {
    let bytes = Aes128::new(key.into())
        .decrypt_padded_vec::<Pkcs7>(encrypted)
        .ok()?;
    if bytes.is_empty() || bytes.len() > limit {
        return None;
    }
    if limit == TEXT {
        let text = String::from_utf8(bytes).ok()?;
        if text.trim().is_empty()
            || text.contains('\0')
            || crate::redaction::secret_in_code(&text)
            || crate::redaction::high_risk(&text)
        {
            return None;
        }
        return Some(Content::Text(text));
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
    fn validates_document_type_size_and_content() {
        let key = [42; 16];
        let enc = |v: &[u8]| super::super::upload::encrypt(&key, v);
        assert!(
            matches!(decode(&key,&enc(b"message"),TEXT),Some(Content::Text(t)) if t=="message")
        );
        assert!(
            matches!(decode(&key,&enc(b"\xff\xd8\xffphoto"),IMAGE),Some(Content::Image(s)) if s.starts_with("data:image/jpeg;base64,"))
        );
        assert!(decode(&key, &enc(b"message"), IMAGE).is_none());
        assert!(decode(&key, &enc(&vec![b'x'; TEXT + 1]), TEXT).is_none());
        assert!(decode(&key, &enc(b"token=sk-very-secret-test-placeholder"), TEXT).is_none());
        assert!(decode(&key, b"corrupt", IMAGE).is_none());
    }
}
