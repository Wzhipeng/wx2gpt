use crate::platform;
use base64::Engine;
use serde_json::{json, Value};
use std::io::Read;
use std::time::Duration;

pub const BASE: &str = "https://ilinkai.weixin.qq.com";

/// Hardened HTTPS client: rustls with verification, HTTPS only, no
/// redirects, no proxies, no automatic retries, no pooled reuse.
pub fn hardened_http() -> Result<reqwest::blocking::Client, &'static str> {
    reqwest::blocking::Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .http1_only()
        .pool_max_idle_per_host(0)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "http client setup failed")
}

/// Random per-request `X-WECHAT-UIN`: base64 of a decimal u32.
fn random_uin() -> Result<String, &'static str> {
    let uin = u32::from_ne_bytes(platform::random::<4>()?);
    Ok(base64::engine::general_purpose::STANDARD.encode(uin.to_string()))
}

/// Common iLink headers, without any Authorization.
pub fn with_ilink_headers(
    req: reqwest::blocking::RequestBuilder,
) -> Result<reqwest::blocking::RequestBuilder, &'static str> {
    Ok(req
        .header("AuthorizationType", "ilink_bot_token")
        .header("X-WECHAT-UIN", random_uin()?)
        .header("iLink-App-Id", "bot")
        .header("iLink-App-ClientVersion", "132106"))
}

/// Reads a successful JSON body of at most `limit` bytes.
pub fn read_json_limited(resp: reqwest::blocking::Response, limit: u64) -> Option<Value> {
    if !resp.status().is_success() || resp.content_length().is_some_and(|n| n > limit) {
        return None;
    }
    let mut buf = Vec::new();
    resp.take(limit + 1).read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > limit {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

pub(super) fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

pub(super) fn nonempty(v: &Value, key: &str) -> Option<String> {
    str_at(v, key)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

pub(super) fn base_info() -> Value {
    json!({ "channel_version": "2.4.10", "bot_agent": concat!("wx2gpt/", env!("CARGO_PKG_VERSION")) })
}

pub fn business_ok(v: &Value) -> bool {
    v.is_object()
        && ["ret", "errcode"].iter().all(|k| match v.get(*k) {
            None | Some(Value::Null) => true,
            Some(x) => x.as_i64() == Some(0),
        })
}

/// Positive u64 given as a JSON number or an all-digit string.
pub fn positive_u64(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64().filter(|n| *n > 0),
        Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
            s.parse::<u64>().ok().filter(|n| *n > 0)
        }
        _ => None,
    }
}
