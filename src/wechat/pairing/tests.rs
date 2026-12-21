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
    assert!(parse_start(
        &json!({ "ret": 1, "qrcode": "a", "qrcode_img_content": "https://liteapp.weixin.qq.com/q" })
    )
    .is_none());
}

fn good() -> Value {
    json!({ "status": "confirmed", "bot_token": "tok.123", "ilink_bot_id": "abc@im.bot",
        "ilink_user_id": "owner@im.wechat", "baseurl": "https://ilinkai.weixin.qq.com" })
}

#[test]
fn status_validation() {
    let st = |s: &str| parse_status(&json!({ "status": s }));
    assert!(matches!(st("wait"), Ok(Status::Wait)));
    assert!(matches!(st("scaned"), Ok(Status::Scanned)));
    assert!(matches!(st("scanned"), Ok(Status::Scanned)));
    assert!(matches!(st("expired"), Ok(Status::Expired)));
    assert!(matches!(st("need_verifycode"), Ok(Status::NeedVerifyCode)));
    assert!(matches!(
        st("confirmed_but_need_verifycode"),
        Ok(Status::NeedVerifyCode)
    ));
    assert!(matches!(
        st("verify_code_blocked"),
        Ok(Status::VerifyBlocked)
    ));
    assert!(matches!(st("binded_redirect"), Ok(Status::AlreadyBound)));
    assert!(matches!(
        st("scaned_but_redirect"),
        Ok(Status::Redirect(None))
    ));
    assert!(st("other").is_err());
    assert!(st("confirmed_ok").is_err(), "only the exact confirmed");

    match parse_status(&good()) {
        Ok(Status::Confirmed(c)) => {
            assert_eq!(
                (
                    c.bot.as_str(),
                    c.owner.as_str(),
                    c.token.as_str(),
                    c.base.as_str()
                ),
                ("abc-im-bot", "owner@im.wechat", "tok.123", http::BASE)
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
        ("baseurl", json!("http://ilinkai.weixin.qq.com")),
        ("baseurl", json!("https://ilinkai.weixin.qq.com/path")),
        ("baseurl", json!("https://idc-01.weixin.qq.com")),
    ] {
        let mut bad = good();
        bad[k] = v;
        assert!(parse_status(&bad).is_err(), "{k}");
    }
    assert!(verify_code_ok("1234") && !verify_code_ok("12") && !verify_code_ok("12 34"));
}

#[test]
fn trusted_bases_and_redirects_are_kept() {
    let mut idc = good();
    idc["baseurl"] = json!("https://idc-12.weixin.qq.com/");
    match parse_status(&idc) {
        Ok(Status::Confirmed(c)) => assert_eq!(c.base, "https://idc-12.weixin.qq.com"),
        _ => panic!("trusted base"),
    }
    let mut missing = good();
    missing.as_object_mut().unwrap().remove("baseurl");
    assert!(matches!(parse_status(&missing), Ok(Status::Confirmed(c)) if c.base == http::BASE));
    let redirect =
        |h: &str| parse_status(&json!({ "status": "scaned_but_redirect", "redirect_host": h }));
    assert!(
        matches!(redirect("idc-3.weixin.qq.com"), Ok(Status::Redirect(Some(h))) if h == "idc-3.weixin.qq.com")
    );
    for bad in [
        "evil.example",
        "https://idc-3.weixin.qq.com",
        "idc-3.weixin.qq.com:443",
        "idc-3.weixin.qq.com.evil.example",
        "10.0.0.1",
    ] {
        assert!(matches!(redirect(bad), Ok(Status::Redirect(None))), "{bad}");
    }
}

#[test]
fn http_statuses_are_classified() {
    assert_eq!(classify(200), None);
    for t in [408, 429, 500, 502, 503, 504] {
        assert_eq!(classify(t), Some(Fetch::Transient), "{t}");
    }
    for r in [301, 302, 307, 308, 400, 401, 403, 404] {
        assert_eq!(classify(r), Some(Fetch::Rejected), "{r}");
    }
}

#[test]
fn status_polls_send_only_app_headers_and_only_to_trusted_hosts() {
    let client = reqwest::blocking::Client::new();
    let req = http::with_app_headers(client.get("https://ilinkai.weixin.qq.com/x"))
        .build()
        .unwrap();
    let mut names: Vec<&str> = req.headers().keys().map(|k| k.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["ilink-app-clientversion", "ilink-app-id"]);
    let pairing = Pairing::new().unwrap();
    // Refused locally, before any connection.
    assert_eq!(
        pairing.status("evil.example", "q", None).err(),
        Some(Fetch::Rejected)
    );
    assert_eq!(
        pairing
            .status("ilinkai.weixin.qq.com", "q", Some("12 34"))
            .err(),
        Some(Fetch::Rejected)
    );
}

#[test]
fn malformed_bases_and_redirects_never_confirm() {
    for base in [
        json!(42),
        json!(null),
        json!(""),
        json!(true),
        json!(["https://ilinkai.weixin.qq.com"]),
        json!({}),
    ] {
        let mut v = good();
        v["baseurl"] = base.clone();
        assert_eq!(parse_status(&v).err(), Some(Bad::Server), "{base}");
    }
    for host in [
        json!("evil.example"),
        json!(7),
        json!(null),
        json!("https://idc-1.weixin.qq.com"),
    ] {
        let mut v = good();
        v["redirect_host"] = host.clone();
        assert_eq!(parse_status(&v).err(), Some(Bad::Server), "{host}");
    }
    let mut trusted = good();
    trusted["redirect_host"] = json!("idc-1.weixin.qq.com");
    assert!(matches!(parse_status(&trusted), Ok(Status::Confirmed(_))));
    for host in [json!(5), json!(null)] {
        let v = json!({ "status": "scaned_but_redirect", "redirect_host": host });
        assert!(matches!(parse_status(&v), Ok(Status::Redirect(None))));
    }
}
