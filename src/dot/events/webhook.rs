//! Webhook destinations, signatures and the pinned HTTPS sender.
//!
//! A destination must be an HTTPS URL on a trusted OpenAI host, with the
//! default port, no credentials and no fragment. Its DNS answers are resolved
//! once, must all be public addresses, and the connection is pinned to them.
//! No proxy, no redirects, no retries. URLs, secrets and bodies are never logged.

use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use base64::Engine;
use serde_json::Value;

const TRUSTED_SUFFIXES: [&str; 2] = ["openai.com", "chatgpt.com"];
const MAX_URL: usize = 2048;
const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESPONSE: u64 = 16 << 10;
pub const SECRET_PREFIX: &str = "whsec_";

/// A validated webhook URL. The host is kept for pinning only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub url: String,
    pub host: String,
}

fn trusted_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h.len() <= 253
        && h.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
        && TRUSTED_SUFFIXES
            .iter()
            .any(|s| h == *s || h.ends_with(&format!(".{s}")))
}

/// Accepts only `https://<trusted host>/<path>` without port, userinfo,
/// fragment, whitespace or control characters.
pub fn parse_destination(url: &str) -> Option<Destination> {
    if url.len() > MAX_URL || !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains('#') {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let (authority, path) = match rest.find(['/', '?']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains(['@', ':', '[', ']', '\\']) || !trusted_host(authority) {
        return None;
    }
    if !path.starts_with('/') || path.starts_with("//") {
        return None;
    }
    Some(Destination {
        url: url.to_owned(),
        host: authority.to_ascii_lowercase(),
    })
}

/// Decodes `whsec_` + standard base64 into a 24..=64 byte key.
pub fn parse_secret(secret: &str) -> Option<Vec<u8>> {
    let encoded = secret.strip_prefix(SECRET_PREFIX)?;
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .ok()?;
    (24..=64).contains(&key.len()).then_some(key)
}

/// `v1,` + base64(HMAC-SHA256(key, id "." timestamp "." body)).
pub fn signature(key: &[u8], id: &str, timestamp: u64, body: &[u8]) -> String {
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, key);
    let mut ctx = ring::hmac::Context::with_key(&key);
    ctx.update(id.as_bytes());
    ctx.update(b".");
    ctx.update(timestamp.to_string().as_bytes());
    ctx.update(b".");
    ctx.update(body);
    let tag = ctx.sign();
    format!(
        "v1,{}",
        base64::engine::general_purpose::STANDARD.encode(tag.as_ref())
    )
}

/// Only globally routable unicast addresses: public IPv4, and IPv6 inside
/// 2000::/3 minus documentation, transition, tunnelling and special-purpose
/// prefixes. Mapped, compatible, NAT64 and scoped forms are refused.
pub fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            !(v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_unspecified()
                || v4.is_multicast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 192 && o[1] == 88 && o[2] == 99)
                || (o[0] == 198 && (18..20).contains(&o[1]))
                || o[0] >= 240)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            (s[0] & 0xe000) == 0x2000
                // 2001::/23: Teredo, ORCHID, benchmarking and other IETF assignments.
                && !(s[0] == 0x2001 && s[1] < 0x0200)
                // 2001:db8::/32 and 3fff::/20 documentation.
                && !(s[0] == 0x2001 && s[1] == 0x0db8)
                && (s[0] & 0xfff0) != 0x3ff0
                // 2002::/16 6to4.
                && s[0] != 0x2002
        }
    }
}

/// Resolves once; every answer must be public. The client is pinned to them.
fn pinned_client(dest: &Destination) -> Result<reqwest::blocking::Client, &'static str> {
    let addrs: Vec<SocketAddr> = (dest.host.as_str(), 443)
        .to_socket_addrs()
        .map_err(|_| "destination did not resolve")?
        .collect();
    if addrs.is_empty() || !addrs.iter().all(|a| public_ip(a.ip())) {
        return Err("destination resolved to a non-public address");
    }
    reqwest::blocking::Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .http1_only()
        .pool_max_idle_per_host(0)
        .connect_timeout(SEND_TIMEOUT)
        .timeout(SEND_TIMEOUT)
        .resolve_to_addrs(&dest.host, &addrs)
        .build()
        .map_err(|_| "http client setup failed")
}

#[derive(Debug, PartialEq, Eq)]
pub enum SendError {
    /// Rejected before any byte left this Mac.
    Refused(&'static str),
    /// Sent, but no 2xx answer arrived. The outcome is unknown.
    Failed,
    Timeout,
}

/// Signs and POSTs `body` once. Returns the bounded response body on 2xx.
pub fn post(
    dest: &Destination,
    key: &[u8],
    subscription_id: &str,
    webhook_id: &str,
    timestamp: u64,
    body: &[u8],
) -> Result<Vec<u8>, SendError> {
    let client = pinned_client(dest).map_err(SendError::Refused)?;
    let resp = client
        .post(&dest.url)
        .header("content-type", "application/json")
        .header("webhook-id", webhook_id)
        .header("webhook-timestamp", timestamp.to_string())
        .header(
            "webhook-signature",
            signature(key, webhook_id, timestamp, body),
        )
        .header("X-MCP-Subscription-Id", subscription_id)
        .body(body.to_vec())
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                SendError::Timeout
            } else {
                SendError::Failed
            }
        })?;
    if !resp.status().is_success() {
        return Err(SendError::Failed);
    }
    let mut buf = Vec::new();
    resp.take(MAX_RESPONSE + 1)
        .read_to_end(&mut buf)
        .map_err(|_| SendError::Failed)?;
    if buf.len() as u64 > MAX_RESPONSE {
        return Err(SendError::Failed);
    }
    Ok(buf)
}

/// Verification response must echo the exact challenge.
pub fn challenge_echoed(body: &[u8], challenge: &str) -> bool {
    serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|v| {
            v.get("challenge")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .is_some_and(|c| crate::platform::ct_eq(&c, challenge))
}

/// UTC RFC 3339 with seconds, e.g. `2026-12-20T11:00:00Z`.
pub fn rfc3339(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    #[test]
    fn destinations_are_trusted_https_only() {
        let ok = parse_destination("https://hooks.openai.com/mcp/events?x=1").unwrap();
        assert_eq!(ok.host, "hooks.openai.com");
        assert!(parse_destination("https://chatgpt.com/hook").is_some());
        for bad in [
            "http://hooks.openai.com/x",
            "https://hooks.openai.com:8443/x",
            "https://user:pw@hooks.openai.com/x",
            "https://hooks.openai.com/x#frag",
            "https://evilopenai.com/x",
            "https://openai.com.evil.example/x",
            "https://hooks.openai.com//evil.example",
            "https://[::1]/x",
            "https://127.0.0.1/x",
            "https://hooks.openai.com/a b",
            "https://-bad.openai.com/x",
            "",
        ] {
            assert!(parse_destination(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn secrets_and_signatures() {
        let key = [7u8; 32];
        let encoded = format!(
            "whsec_{}",
            base64::engine::general_purpose::STANDARD.encode(key)
        );
        assert_eq!(parse_secret(&encoded).unwrap(), key);
        assert!(parse_secret("whsec_short").is_none());
        assert!(parse_secret(&encoded[6..]).is_none());
        let short = format!(
            "whsec_{}",
            base64::engine::general_purpose::STANDARD.encode([1u8; 16])
        );
        assert!(parse_secret(&short).is_none());
        // Standard Webhooks reference vector.
        let key = base64::engine::general_purpose::STANDARD
            .decode("MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw")
            .unwrap();
        let sig = signature(
            &key,
            "msg_p5jXN8AQM9LWM0D4loKWxJek",
            1614265330,
            br#"{"test": 2432232314}"#,
        );
        assert_eq!(sig, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
    }

    #[test]
    fn only_public_addresses() {
        for ip in [
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1)),
            IpAddr::V4(Ipv4Addr::new(0, 1, 2, 3)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6("fd00::1".parse().unwrap()),
            IpAddr::V6("fe80::1".parse().unwrap()),
            IpAddr::V6("::ffff:10.0.0.1".parse().unwrap()),
            IpAddr::V6("::ffff:104.18.1.1".parse().unwrap()),
            IpAddr::V6("::104.18.1.1".parse().unwrap()),
            IpAddr::V6("64:ff9b::6812:101".parse().unwrap()),
            IpAddr::V6("2001::1".parse().unwrap()),
            IpAddr::V6("2001:db8::1".parse().unwrap()),
            IpAddr::V6("2002:6812:101::1".parse().unwrap()),
            IpAddr::V6("3fff::1".parse().unwrap()),
            IpAddr::V6("ff02::1".parse().unwrap()),
            IpAddr::V6("fec0::1".parse().unwrap()),
            IpAddr::V4(Ipv4Addr::new(192, 88, 99, 1)),
        ] {
            assert!(!public_ip(ip), "{ip}");
        }
        assert!(public_ip(IpAddr::V4(Ipv4Addr::new(104, 18, 1, 1))));
        assert!(public_ip(IpAddr::V6("2606:4700::1".parse().unwrap())));
    }

    #[test]
    fn challenges_and_timestamps() {
        assert!(challenge_echoed(br#"{"challenge":"abc"}"#, "abc"));
        assert!(!challenge_echoed(br#"{"challenge":"abd"}"#, "abc"));
        assert!(!challenge_echoed(b"abc", "abc"));
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1_798_369_200), "2026-12-27T11:00:00Z");
        assert_eq!(rfc3339(951_782_400), "2000-02-29T00:00:00Z");
    }
}
