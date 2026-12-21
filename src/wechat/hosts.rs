//! The iLink hosts wx2gpt may talk to. A pairing redirect or a confirmed
//! base URL is accepted only if it names one of these exactly: no suffix
//! matching, ports, user info, paths, IP addresses or plain HTTP. Tokens and
//! verification codes are only ever sent to a host that passed here.

use super::http::BASE;

const EXACT: [&str; 2] = ["ilinkai.weixin.qq.com", "ilinkai.wechat.com"];
const IDC_PREFIX: &str = "idc-";
const IDC_SUFFIX: &str = ".weixin.qq.com";

/// `ilinkai.weixin.qq.com`, `ilinkai.wechat.com` or `idc-N.weixin.qq.com`
/// with N one to three digits, written canonically (no leading zero).
pub fn trusted_host(host: &str) -> bool {
    if EXACT.contains(&host) {
        return true;
    }
    host.strip_prefix(IDC_PREFIX)
        .and_then(|rest| rest.strip_suffix(IDC_SUFFIX))
        .is_some_and(|n| {
            (1..=3).contains(&n.len())
                && n.bytes().all(|b| b.is_ascii_digit())
                && (n == "0" || !n.starts_with('0'))
        })
}

/// The origin `https://host` for a trusted bare host.
pub fn origin(host: &str) -> Option<String> {
    trusted_host(host).then(|| format!("https://{host}"))
}

/// The host of a base URL that is exactly a trusted origin, with at most
/// one trailing slash; anything else is refused.
pub fn origin_host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    let host = rest.strip_suffix('/').unwrap_or(rest);
    trusted_host(host).then_some(host)
}

/// A stored or received base URL as the normalized origin.
pub fn normalized_origin(url: &str) -> Option<String> {
    origin_host(url).and_then(origin)
}

/// The fixed host used for new QR codes and old profiles.
pub fn default_host() -> &'static str {
    BASE.trim_start_matches("https://")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_hosts_are_trusted() {
        for ok in [
            "ilinkai.weixin.qq.com",
            "ilinkai.wechat.com",
            "idc-0.weixin.qq.com",
            "idc-7.weixin.qq.com",
            "idc-42.weixin.qq.com",
            "idc-999.weixin.qq.com",
        ] {
            assert!(trusted_host(ok), "{ok}");
        }
        for bad in [
            "",
            "ILINKAI.weixin.qq.com",
            "ilinkai.weixin.qq.com.",
            "ilinkai.weixin.qq.com.evil.com",
            "evil.ilinkai.weixin.qq.com",
            "ilinkai.weixin.qq.com:443",
            "user@ilinkai.weixin.qq.com",
            "ilinkai.weixin.qq.com/x",
            "idc-.weixin.qq.com",
            "idc-1000.weixin.qq.com",
            "idc-01.weixin.qq.com",
            "idc-1a.weixin.qq.com",
            "idc-1.weixin.qq.com.evil",
            "idc-1.wechat.com",
            "idc-1.idc-2.weixin.qq.com",
            "127.0.0.1",
            "[::1]",
            "weixin.qq.com",
        ] {
            assert!(!trusted_host(bad), "{bad}");
        }
    }

    #[test]
    fn base_urls_are_origins_only() {
        assert_eq!(
            normalized_origin("https://idc-3.weixin.qq.com/").as_deref(),
            Some("https://idc-3.weixin.qq.com")
        );
        assert_eq!(
            normalized_origin("https://ilinkai.wechat.com").as_deref(),
            Some("https://ilinkai.wechat.com")
        );
        for bad in [
            "http://ilinkai.weixin.qq.com",
            "https://ilinkai.weixin.qq.com//",
            "https://ilinkai.weixin.qq.com/path",
            "https://ilinkai.weixin.qq.com:8443",
            "https://ilinkai.weixin.qq.com?x",
            "https://a@ilinkai.weixin.qq.com",
            "https://evil.example",
            "ilinkai.weixin.qq.com",
        ] {
            assert!(normalized_origin(bad).is_none(), "{bad}");
        }
        assert_eq!(default_host(), "ilinkai.weixin.qq.com");
        assert_eq!(origin(default_host()).as_deref(), Some(BASE));
    }
}
