use super::super::http::{base_info, business_ok, nonempty};
use super::{Attachment, Client};
use crate::platform;
use aes::Aes128;
use base64::{engine::general_purpose::STANDARD, Engine};
use cipher::{block_padding::Pkcs7, BlockEncrypt, KeyInit};
use reqwest::Url;
use serde_json::{json, Value};
use std::time::Duration;

const UPLOAD_URL: &str = "https://novac2c.cdn.weixin.qq.com/c2c/upload";
const TIMEOUT: Duration = Duration::from_secs(25);
const MAX_PARAM: usize = 8192;

// Reject alternate hosts, credentials, redirects and arbitrary paths.
// A failed validation must not cause a second, fallback upload.
pub(super) fn upload_url(ticket: &Value, file_key: &str) -> Option<Url> {
    if !business_ok(ticket) {
        return None;
    }
    if let Some(full) = ticket.get("upload_full_url").filter(|v| !v.is_null()) {
        let value = full.as_str()?;
        if !value.is_empty() {
            if value.len() > MAX_PARAM || value.split_once('?')?.0 != UPLOAD_URL {
                return None;
            }
            let url = Url::parse(value).ok()?;
            return (url.fragment().is_none() && !url.query()?.is_empty()).then_some(url);
        }
    }
    let param = nonempty(ticket, "upload_param")?;
    if param.len() > MAX_PARAM {
        return None;
    }
    let mut url = Url::parse(UPLOAD_URL).ok()?;
    url.query_pairs_mut()
        .append_pair("encrypted_query_param", &param)
        .append_pair("filekey", file_key);
    Some(url)
}

// The iLink wire format mandates independent AES blocks with PKCS#7
// padding and an MD5 content identifier. Neither authenticates the sender.
pub(super) fn encrypt(key: &[u8; 16], bytes: &[u8]) -> Vec<u8> {
    Aes128::new(key.into()).encrypt_padded_vec::<Pkcs7>(bytes)
}

/// Why an upload did not finish.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadError {
    /// Access changed before any bytes were sent to the CDN.
    Withheld,
    Failed(&'static str),
}

impl From<&'static str> for UploadError {
    fn from(why: &'static str) -> Self {
        UploadError::Failed(why)
    }
}

impl UploadError {
    pub fn reason(self) -> &'static str {
        match self {
            UploadError::Withheld => "access changed before the upload",
            UploadError::Failed(why) => why,
        }
    }
}

impl Client {
    /// Uploads `file` to the CDN. `still_allowed` is asked right before the
    /// upload ticket is requested and again between the ticket and the CDN
    /// transfer, so no bytes leave once access has changed.
    pub(super) fn upload(
        &self,
        file: &Attachment,
        still_allowed: &dyn Fn() -> bool,
    ) -> Result<(Value, usize), UploadError> {
        if !still_allowed() {
            return Err(UploadError::Withheld);
        }
        let key = platform::random::<16>()?;
        let file_key = platform::hex(&platform::random::<16>()?);
        let encrypted = encrypt(&key, &file.bytes);
        let size = encrypted.len();
        let key_hex = platform::hex(&key);
        let request = json!({
            "base_info":base_info(),
            "filekey":file_key,
            "media_type":file.kind.upload_type(),
            "to_user_id":self.account().owner,
            "rawsize":file.bytes.len(),
            "rawfilemd5":format!("{:x}",md5::compute(&file.bytes)),
            "filesize":size,
            "no_need_thumb":true,
            "aeskey":key_hex,
        });
        let ticket = self
            .post("/ilink/bot/getuploadurl", &request, TIMEOUT, 64 << 10)
            .map_err(|_| "upload ticket request failed")?;
        let url = upload_url(&ticket, &file_key)
            .ok_or("WeChat rejected upload or returned an untrusted destination")?;
        if !still_allowed() {
            return Err(UploadError::Withheld);
        }
        // Deliberately omit all API and account headers on the CDN host.
        let response = self
            .http
            .post(url)
            .timeout(TIMEOUT)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(encrypted)
            .send()
            .map_err(|_| "CDN upload failed")?;
        if response.status() != reqwest::StatusCode::OK {
            return Err("CDN did not accept media".into());
        }
        let param = response
            .headers()
            .get("x-encrypted-param")
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.trim().is_empty() && s.len() <= MAX_PARAM)
            .ok_or("missing CDN receipt")?;
        Ok((
            json!({"encrypt_query_param":param,"aes_key":STANDARD.encode(&key_hex),"encrypt_type":1}),
            size,
        ))
    }
}
