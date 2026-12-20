//! Native WeChat QR pairing against the fixed iLink endpoint.
//!
//! The QR payload, status URLs, verify codes and tokens are never printed or
//! written anywhere; callers only see typed results.

use std::time::Duration;

use serde_json::{json, Value};

use super::{
    account,
    http::{self, BASE},
};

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
}

#[derive(Clone, PartialEq, Eq)]
pub enum Status {
    Wait,
    Scanned,
    Expired,
    NeedVerifyCode,
    VerifyBlocked,
    /// Any redirect variant: never followed.
    Redirected,
    Confirmed(Confirmed),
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

pub fn parse_status(v: &Value) -> Result<Status, &'static str> {
    if !http::business_ok(v) {
        return Err("pairing rejected by the server");
    }
    let status = v
        .get("status")
        .and_then(Value::as_str)
        .ok_or("unexpected pairing response")?;
    Ok(match status {
        "wait" => Status::Wait,
        "scaned" | "scanned" => Status::Scanned,
        "expired" => Status::Expired,
        "need_verifycode" => Status::NeedVerifyCode,
        "verify_code_blocked" => Status::VerifyBlocked,
        "binded_redirect" | "scaned_but_redirect" => Status::Redirected,
        "confirmed" => {
            let s = |k: &str| v.get(k).and_then(Value::as_str);
            let token = s("bot_token")
                .filter(|t| account::token_ok(t))
                .ok_or("invalid pairing result")?;
            let bot = s("ilink_bot_id")
                .and_then(account::normalize_bot_id)
                .ok_or("invalid pairing result")?;
            let owner = s("ilink_user_id")
                .filter(|o| account::owner_ok(o))
                .ok_or("invalid pairing result")?;
            if let Some(base) = s("baseurl") {
                if !account::base_ok(base) {
                    return Err("pairing result names an unexpected server");
                }
            }
            Status::Confirmed(Confirmed {
                bot,
                owner: owner.to_owned(),
                token: token.to_owned(),
            })
        }
        _ => return Err("unexpected pairing status"),
    })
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

    pub fn start(&self) -> Result<QrStart, &'static str> {
        let req = self
            .http
            .post(format!("{BASE}/ilink/bot/get_bot_qrcode"))
            .query(&[("bot_type", "3")])
            .timeout(START_TIMEOUT)
            .json(&json!({ "local_token_list": [] }));
        let resp = http::with_ilink_headers(req)?
            .send()
            .map_err(|_| "could not reach WeChat")?;
        let v = http::read_json_limited(resp, MAX_BODY).ok_or("unexpected pairing response")?;
        parse_start(&v).ok_or("unexpected pairing response")
    }

    /// One long-poll of the QR status. A client-side timeout means "still waiting".
    pub fn status(&self, qrcode: &str, verify_code: Option<&str>) -> Result<Status, &'static str> {
        let mut query = vec![("qrcode", qrcode)];
        if let Some(code) = verify_code {
            if !verify_code_ok(code) {
                return Err("invalid verification code");
            }
            query.push(("verify_code", code));
        }
        let req = self
            .http
            .get(format!("{BASE}/ilink/bot/get_qrcode_status"))
            .query(&query)
            .timeout(STATUS_TIMEOUT);
        let resp = match http::with_ilink_headers(req)?.send() {
            Ok(r) => r,
            Err(e) if e.is_timeout() => return Ok(Status::Wait),
            Err(_) => return Err("could not reach WeChat"),
        };
        let v = http::read_json_limited(resp, MAX_BODY).ok_or("unexpected pairing response")?;
        parse_status(&v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_validation() {
        let ok = json!({ "qrcode": "abc123", "qrcode_img_content": "https://liteapp.weixin.qq.com/q/abc?x=1" });
        let s = parse_start(&ok).unwrap();
        assert_eq!(s.qrcode, "abc123");
        for bad in [
            "http://liteapp.weixin.qq.com/q",
            "https://liteapp.weixin.qq.com.evil.com/q",
            "https://liteapp.weixin.qq.com@evil.com/q",
            "https://evil.com/https://liteapp.weixin.qq.com/",
            "https://liteapp.weixin.qq.com/",
            "https://liteapp.weixin.qq.com/\\evil.com",
            "https://liteapp.weixin.qq.com//evil.com",
            "https://liteapp.weixin.qq.com/a b",
            "",
        ] {
            let v = json!({ "qrcode": "abc", "qrcode_img_content": bad });
            assert!(parse_start(&v).is_none(), "{bad}");
        }
        assert!(parse_start(
            &json!({ "qrcode": "", "qrcode_img_content": "https://liteapp.weixin.qq.com/q" })
        )
        .is_none());
        assert!(parse_start(&json!({ "ret": 1, "qrcode": "a", "qrcode_img_content": "https://liteapp.weixin.qq.com/q" })).is_none());
    }

    #[test]
    fn status_validation() {
        let st = |s: &str| parse_status(&json!({ "status": s }));
        assert!(matches!(st("wait"), Ok(Status::Wait)));
        assert!(matches!(st("scaned"), Ok(Status::Scanned)));
        assert!(matches!(st("expired"), Ok(Status::Expired)));
        assert!(matches!(st("need_verifycode"), Ok(Status::NeedVerifyCode)));
        assert!(matches!(
            st("verify_code_blocked"),
            Ok(Status::VerifyBlocked)
        ));
        assert!(matches!(st("binded_redirect"), Ok(Status::Redirected)));
        assert!(matches!(st("scaned_but_redirect"), Ok(Status::Redirected)));
        assert!(st("other").is_err());

        let good = json!({ "status": "confirmed", "bot_token": "tok.123", "ilink_bot_id": "abc@im.bot",
            "ilink_user_id": "owner@im.wechat", "baseurl": "https://ilinkai.weixin.qq.com" });
        match parse_status(&good) {
            Ok(Status::Confirmed(c)) => {
                assert_eq!(
                    (c.bot.as_str(), c.owner.as_str(), c.token.as_str()),
                    ("abc-im-bot", "owner@im.wechat", "tok.123")
                );
            }
            _ => panic!("expected confirmed"),
        }
        for (k, v) in [
            ("bot_token", json!("")),
            ("bot_token", json!("a b")),
            ("ilink_bot_id", json!("../x")),
            ("ilink_user_id", json!("")),
            ("baseurl", json!("https://evil.example")),
        ] {
            let mut bad = good.clone();
            bad[k] = v;
            assert!(parse_status(&bad).is_err(), "{k}");
        }
        assert!(verify_code_ok("1234") && !verify_code_ok("12") && !verify_code_ok("12 34"));
    }
}
