//! Native WeChat QR pairing against iLink.
//!
//! A new code always comes from the fixed host. Status polling may move to
//! another host only when the server names a trusted one (see `hosts`).
//! The QR payload, status URLs, hosts, verify codes and tokens are never
//! printed or written anywhere; callers only see typed results.

mod flow;

use std::io::Read;
use std::time::Duration;

use serde_json::{json, Value};

use super::{account, hosts, http};

pub use flow::{Failure, Flow, Progress, Reason, Step};

pub const QR_TTL: Duration = Duration::from_secs(5 * 60);
const START_TIMEOUT: Duration = Duration::from_secs(15);
const STATUS_TIMEOUT: Duration = Duration::from_secs(35);
const MAX_BODY: u64 = 64 << 10;
const QR_HOST_PREFIX: &str = "https://liteapp.weixin.qq.com/";
const MAX_QR_CONTENT: usize = 2048;

/// A new pairing QR. `qrcode` is the opaque poll handle; `content` is what
/// the phone scans and must be rendered in memory only.
#[derive(Clone, PartialEq, Eq)]
pub struct QrStart {
    pub qrcode: String,
    pub content: String,
}

/// Credentials from a confirmed scan. Not Debug, so it cannot be logged.
#[derive(Clone, PartialEq, Eq)]
pub struct Confirmed {
    /// Normalized `xxx-im-bot`.
    pub bot: String,
    pub owner: String,
    pub token: String,
    /// The validated origin for later API calls, `https://host`.
    pub base: String,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    Wait,
    Scanned,
    Expired,
    /// `need_verifycode` or `confirmed_but_need_verifycode`: a code is
    /// needed before anything is confirmed.
    NeedVerifyCode,
    VerifyBlocked,
    /// `binded_redirect`: this WeChat already has a bot binding.
    AlreadyBound,
    /// `scaned_but_redirect`: keep polling on the named host, if trusted.
    Redirect(Option<String>),
    Confirmed(Confirmed),
}

/// Why a status reply could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bad {
    /// A business error code or an unknown status.
    Response,
    /// `confirmed` with missing or malformed credentials.
    Result,
    /// `confirmed` naming a server that is not trusted.
    Server,
}

/// Why one request gave no usable answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetch {
    /// The long poll ended without news.
    Timeout,
    /// Connection, gateway or overload trouble: worth retrying.
    Transient,
    /// The server or this client refused the request.
    Rejected,
}

fn opaque_ok(s: &str, max: usize) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_graphic())
}

/// QR content must be an HTTPS URL on liteapp.weixin.qq.com, nothing else.
pub fn qr_content_ok(url: &str) -> bool {
    opaque_ok(url, MAX_QR_CONTENT)
        && url.strip_prefix(QR_HOST_PREFIX).is_some_and(|rest| {
            !rest.is_empty() && !rest.contains(['@', '\\']) && !rest.starts_with('/')
        })
}

pub fn parse_start(v: &Value) -> Option<QrStart> {
    if !http::business_ok(v) {
        return None;
    }
    let qrcode = v.get("qrcode")?.as_str()?;
    let content = v.get("qrcode_img_content")?.as_str()?;
    (opaque_ok(qrcode, 512) && qr_content_ok(content)).then(|| QrStart {
        qrcode: qrcode.to_owned(),
        content: content.to_owned(),
    })
}

/// Valid verify codes are short ASCII alphanumerics typed locally.
pub fn verify_code_ok(code: &str) -> bool {
    (4..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn parse_status(v: &Value) -> Result<Status, Bad> {
    if !http::business_ok(v) {
        return Err(Bad::Response);
    }
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let status = s("status").ok_or(Bad::Response)?;
    Ok(match status {
        "wait" => Status::Wait,
        "scaned" | "scanned" => Status::Scanned,
        "expired" => Status::Expired,
        "need_verifycode" | "confirmed_but_need_verifycode" => Status::NeedVerifyCode,
        "verify_code_blocked" => Status::VerifyBlocked,
        "binded_redirect" => Status::AlreadyBound,
        "scaned_but_redirect" => Status::Redirect(
            s("redirect_host")
                .filter(|h| hosts::trusted_host(h))
                .map(str::to_owned),
        ),
        "confirmed" => Status::Confirmed(confirmed(v)?),
        _ => return Err(Bad::Response),
    })
}

/// The credentials of an exact `confirmed`. A base URL, when given, must
/// be a trusted origin on its own; none means the fixed host.
fn confirmed(v: &Value) -> Result<Confirmed, Bad> {
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let token = s("bot_token")
        .filter(|t| account::token_ok(t))
        .ok_or(Bad::Result)?;
    let bot = s("ilink_bot_id")
        .and_then(account::normalize_bot_id)
        .ok_or(Bad::Result)?;
    let owner = s("ilink_user_id")
        .filter(|o| account::owner_ok(o))
        .ok_or(Bad::Result)?;
    // Only a missing key means the fixed host; any other value must be a
    // trusted origin string, so a wrong type is never mistaken for none.
    let base = match v.get("baseurl") {
        None => http::BASE.to_owned(),
        Some(Value::String(url)) => hosts::normalized_origin(url).ok_or(Bad::Server)?,
        Some(_) => return Err(Bad::Server),
    };
    // A redirect next to credentials must be trusted too, or nothing counts.
    match v.get("redirect_host") {
        None => {}
        Some(Value::String(h)) if hosts::trusted_host(h) => {}
        Some(_) => return Err(Bad::Server),
    }
    Ok(Confirmed {
        bot,
        owner: owner.to_owned(),
        token: token.to_owned(),
        base,
    })
}

/// What an HTTP status means for a pairing request.
fn classify(code: u16) -> Option<Fetch> {
    match code {
        200..=299 => None,
        408 | 429 | 500..=599 => Some(Fetch::Transient),
        // Redirects are never followed; anything else is a refusal.
        _ => Some(Fetch::Rejected),
    }
}

fn read_body(resp: reqwest::blocking::Response) -> Result<Value, Fetch> {
    if let Some(f) = classify(resp.status().as_u16()) {
        return Err(f);
    }
    if resp.content_length().is_some_and(|n| n > MAX_BODY) {
        return Err(Fetch::Rejected);
    }
    let mut buf = Vec::new();
    resp.take(MAX_BODY + 1)
        .read_to_end(&mut buf)
        .map_err(|_| Fetch::Transient)?;
    if buf.len() as u64 > MAX_BODY {
        return Err(Fetch::Rejected);
    }
    serde_json::from_slice(&buf).map_err(|_| Fetch::Rejected)
}

fn sent(r: reqwest::Result<reqwest::blocking::Response>) -> Result<Value, Fetch> {
    match r {
        Ok(resp) => read_body(resp),
        Err(e) if e.is_timeout() => Err(Fetch::Timeout),
        Err(_) => Err(Fetch::Transient),
    }
}

/// Blocking pairing client. Call only from a background thread.
pub struct Pairing {
    http: reqwest::blocking::Client,
}

impl Pairing {
    pub fn new() -> Result<Pairing, &'static str> {
        Ok(Pairing {
            http: http::hardened_http()?,
        })
    }

    /// Asks the fixed host for a new code.
    pub fn start(&self) -> Result<QrStart, Fetch> {
        let req = self
            .http
            .post(format!("{}/ilink/bot/get_bot_qrcode", http::BASE))
            .query(&[("bot_type", "3")])
            .timeout(START_TIMEOUT)
            .json(&json!({ "local_token_list": [] }));
        let req = http::with_ilink_headers(req).map_err(|_| Fetch::Rejected)?;
        let v = match sent(req.send()) {
            Err(Fetch::Timeout) => return Err(Fetch::Transient),
            other => other?,
        };
        parse_start(&v).ok_or(Fetch::Rejected)
    }

    /// One long poll of the QR status on `host`, with the app headers only.
    /// Nothing is sent to a host that is not trusted, and a code only when
    /// it is well formed.
    pub fn status(&self, host: &str, qrcode: &str, code: Option<&str>) -> Result<Value, Fetch> {
        let origin = hosts::origin(host).ok_or(Fetch::Rejected)?;
        let mut query = vec![("qrcode", qrcode)];
        if let Some(code) = code {
            if !verify_code_ok(code) {
                return Err(Fetch::Rejected);
            }
            query.push(("verify_code", code));
        }
        let req = self
            .http
            .get(format!("{origin}/ilink/bot/get_qrcode_status"))
            .query(&query)
            .timeout(STATUS_TIMEOUT);
        sent(http::with_app_headers(req).send())
    }
}

#[cfg(test)]
mod tests;
