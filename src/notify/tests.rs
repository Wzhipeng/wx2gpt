use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::limits::Policy;
use super::limits::{Limiter, Verdict, DUPLICATE_MS, MAX_PER_WINDOW, MIN_GAP_MS, WINDOW_MS};
use super::message::{prepare, source_ok, Kind, Reject, MAX_INPUT, MAX_LINES};
use super::service::{Gate, Sender, Service};
use crate::gateway::PhoneLanguage;
use crate::platform::lock;
use crate::wechat::Delivery;

const ZH: PhoneLanguage = PhoneLanguage::Chinese;

fn shown(source: Option<&str>, raw: &str) -> String {
    prepare(source, raw.as_bytes())
        .unwrap()
        .render(Kind::Info, ZH, 0)
}

#[test]
fn a_notice_names_its_source_and_kind_apart_from_task_results() {
    assert_eq!(
        prepare(Some("备份"), "最近一次备份失败。".as_bytes())
            .unwrap()
            .render(Kind::Alert, ZH, 0),
        "备份　告警\n\n最近一次备份失败。"
    );
    assert_eq!(
        shown(Some("Backup"), "Nightly backup finished\nDuration 12 min\n"),
        "Backup　通知\n\nNightly backup finished\nDuration 12 min"
    );
    assert_eq!(
        shown(
            None,
            "\r\n\n  Build passed  \r\n\n\n\nAll 42 checks green\n\n"
        ),
        "本机　通知\n\nBuild passed\n\nAll 42 checks green"
    );
    assert_eq!(
        prepare(Some("CI"), b"Build fixed").unwrap().render(
            Kind::Recovered,
            PhoneLanguage::English,
            2
        ),
        "CI: recovered\n\nBuild fixed\n\n(The same notice came 2 more times.)"
    );
    // Emoji presentation selectors are dropped, not rejected.
    assert_eq!(
        shown(Some("监控"), "⚠\u{FE0F} CPU high"),
        "监控　通知\n\n⚠ CPU high"
    );
    // Unicode line and paragraph separators are line breaks.
    assert_eq!(shown(None, "a\u{2028}b\u{2029}c"), "本机　通知\n\na\nb\nc");
    // No kind word is a task state.
    for kind in Kind::ALL {
        assert!(!["已完成", "处理中", "结果未知", "没有发送"].contains(&kind.word(ZH)));
    }
}

#[test]
fn limits_lines_and_length() {
    let many: String = (1..=20).map(|i| format!("line {i}\n")).collect();
    let n = prepare(None, many.as_bytes()).unwrap();
    assert_eq!(n.lines(), MAX_LINES);
    assert_eq!(n.body.last().map(String::as_str), Some("…"));
    assert_eq!(n.body[MAX_LINES - 2], "line 7");
    // Exactly eight lines fit without a cut.
    let eight: String = (1..=8).map(|i| format!("line {i}\n")).collect();
    let n = prepare(None, eight.as_bytes()).unwrap();
    assert_eq!(n.lines(), 8);
    assert_eq!(n.body.last().map(String::as_str), Some("line 8"));
    let long = "word ".repeat(100);
    let n = prepare(None, long.as_bytes()).unwrap();
    assert!(n.body[0].chars().count() < 120, "title is clipped");
    assert_eq!(
        prepare(None, &vec![b'a'; MAX_INPUT + 1]),
        Err(Reject::TooLarge)
    );
}

#[test]
fn rejects_empty_control_and_hidden_input() {
    for (raw, reject) in [
        (&b""[..], Reject::Empty),
        (b" \n\t\n ", Reject::Empty),
        (b"\xff\xfe", Reject::Encoding),
        (b"done\x1b[31m red", Reject::Control),
        (b"bell\x07", Reject::Control),
        (b"carriage\rreturn", Reject::Control),
        ("zero\u{200B}width".as_bytes(), Reject::Hidden),
        ("rtl \u{202E}txt".as_bytes(), Reject::Hidden),
        ("tag \u{E0041}".as_bytes(), Reject::Hidden),
        ("selector \u{FE00}".as_bytes(), Reject::Hidden),
    ] {
        assert_eq!(prepare(None, raw), Err(reject), "{raw:?}");
    }
}

#[test]
fn fails_closed_on_likely_secrets_links_and_identifiers() {
    for raw in [
        "token: abc",
        "Authorization: Bearer abcdefgh",
        "key sk-live1234567890",
        "slack xoxb-1234-5678",
        "post to hooks.slack.com/services/T0/B0/X",
        "see https://example.invalid/report",
        "signed link example.invalid/a?sig=1",
        "-----BEGIN PRIVATE KEY-----",
        "path /Users/someone/notes.txt",
        "file ~/Documents/report",
        "id 123e4567-e89b-12d3-a456-426614174000",
        "AbCdEf0123456789AbCdEf0123456789xyz",
        "mail someone@example.invalid",
        "visit www.example.invalid",
        "日志见/tmp/CASE55555/preview.png",
        "密码：CASE77777",
    ] {
        assert_eq!(
            prepare(None, raw.as_bytes()),
            Err(Reject::Sensitive),
            "{raw}"
        );
    }
}

#[test]
fn source_is_a_short_plain_label() {
    for good in [
        "Slack",
        "Backup",
        "CI build",
        "disk-check_2",
        "Mac.mini",
        "备份",
        "备份 nightly",
    ] {
        assert!(source_ok(good), "{good}");
    }
    for bad in [
        "",
        " Slack",
        "Slack ",
        "two  spaces",
        "1password",
        "a-very-long-source-label-over-24",
        "Slack\n",
        "名称\u{200B}",
        "🔥",
        "ｆｕｌｌ",
        "x/y",
        "token=1",
        "sk-abcdefgh",
    ] {
        assert!(!source_ok(bad), "{bad}");
    }
    assert_eq!(prepare(Some("bad/label"), b"ok"), Err(Reject::BadSource));
}

#[test]
fn limiter_suppresses_duplicates_and_floods() {
    let mut l = Limiter::default();
    let (a, b) = ([1u8; 32], [2u8; 32]);
    assert_eq!(l.check(&a, 0, MAX_PER_WINDOW), Verdict::Allow);
    l.record(Some(a), 0);
    assert_eq!(l.check(&b, 1000, MAX_PER_WINDOW), Verdict::TooSoon);
    assert_eq!(l.check(&a, MIN_GAP_MS, MAX_PER_WINDOW), Verdict::Duplicate);
    assert_eq!(l.check(&b, MIN_GAP_MS, MAX_PER_WINDOW), Verdict::Allow);
    assert_eq!(l.check(&a, DUPLICATE_MS, MAX_PER_WINDOW), Verdict::Allow);
    // A definite failure blocks only by rate, not by text.
    let mut l = Limiter::default();
    l.record(None, 0);
    assert_eq!(l.check(&a, MIN_GAP_MS, MAX_PER_WINDOW), Verdict::Allow);
    // Hourly cap, then recovery.
    let mut l = Limiter::default();
    for i in 0..MAX_PER_WINDOW as u64 {
        let d = [i as u8 + 10; 32];
        assert_eq!(l.check(&d, i * MIN_GAP_MS, MAX_PER_WINDOW), Verdict::Allow);
        l.record(Some(d), i * MIN_GAP_MS);
    }
    let late = MAX_PER_WINDOW as u64 * MIN_GAP_MS;
    assert_eq!(l.check(&b, late, MAX_PER_WINDOW), Verdict::HourlyLimit);
    assert_eq!(
        l.check(&b, WINDOW_MS + MIN_GAP_MS, MAX_PER_WINDOW),
        Verdict::Allow
    );
}

struct Switch(AtomicBool, Mutex<Policy>);
impl Gate for Switch {
    fn policy(&self) -> Option<Policy> {
        self.0.load(Ordering::SeqCst).then(|| *lock(&self.1))
    }
}

struct Phone {
    sent: Mutex<Vec<String>>,
    calls: AtomicUsize,
    result: Delivery,
}
impl Sender for Phone {
    fn send(&self, text: &str) -> Delivery {
        self.calls.fetch_add(1, Ordering::SeqCst);
        lock(&self.sent).push(text.to_owned());
        self.result
    }
}

fn service(on: bool, result: Delivery) -> (Service, Arc<Switch>, Arc<Phone>) {
    let policy = Policy {
        hourly_cap: MAX_PER_WINDOW,
        quiet: None,
    };
    let gate = Arc::new(Switch(AtomicBool::new(on), Mutex::new(policy)));
    let phone = Arc::new(Phone {
        sent: Mutex::new(Vec::new()),
        calls: AtomicUsize::new(0),
        result,
    });
    (Service::new(gate.clone(), phone.clone(), ZH), gate, phone)
}

fn send(s: &Service, source: Option<&str>, text: &str, now: u64) -> serde_json::Value {
    let line =
        serde_json::to_vec(&json!({"op": "send", "source": source, "kind": "info", "text": text}))
            .unwrap();
    s.handle(&line, now)
}

#[test]
fn service_rechecks_opt_in_filters_and_limits() {
    let (s, gate, phone) = service(true, Delivery::Confirmed);
    assert_eq!(s.handle(br#"{"op":"check"}"#, 0), json!({"ok": true}));
    assert_eq!(
        send(&s, Some("Backup"), "Backup done", 0),
        json!({"ok": true, "delivery": "accepted"})
    );
    assert_eq!(lock(&phone.sent)[0], "Backup　通知\n\nBackup done");
    assert_eq!(
        send(&s, Some("Backup"), "Backup done", MIN_GAP_MS)["error"],
        "duplicate"
    );
    assert_eq!(send(&s, None, "Other", 1)["error"], "too_soon");
    // The worker filters again, whatever the client checked.
    assert_eq!(
        send(&s, None, "token=abc", MIN_GAP_MS)["error"],
        "sensitive"
    );
    assert_eq!(
        send(&s, Some("../x"), "ok", MIN_GAP_MS)["error"],
        "bad_source"
    );
    // Turned off or revoked: refused immediately, nothing sent.
    gate.0.store(false, Ordering::SeqCst);
    assert_eq!(s.handle(br#"{"op":"check"}"#, 0)["error"], "off");
    assert_eq!(send(&s, None, "Later", 10 * MIN_GAP_MS)["error"], "off");
    assert_eq!(phone.calls.load(Ordering::SeqCst), 1);
    // Malformed or extended requests (e.g. a recipient) are refused.
    gate.0.store(true, Ordering::SeqCst);
    for bad in [
        &br#"{"op":"send","text":"x"}"#[..],
        br#"{"op":"send","source":null,"kind":"info","text":"x","to":"someone"}"#,
        br#"{"op":"send","source":1,"kind":"info","text":"x"}"#,
        br#"{"op":"check","x":1}"#,
        br#"{"op":"exec"}"#,
        b"not json",
    ] {
        assert_eq!(s.handle(bad, 20 * MIN_GAP_MS)["error"], "bad_request");
    }
    assert_eq!(phone.calls.load(Ordering::SeqCst), 1);
}

#[test]
fn uncertain_sends_are_reported_and_never_repeated() {
    let (s, _, phone) = service(true, Delivery::Uncertain);
    assert_eq!(send(&s, None, "Disk almost full", 0)["delivery"], "unknown");
    assert_eq!(
        send(&s, None, "Disk almost full", MIN_GAP_MS)["error"],
        "duplicate"
    );
    assert_eq!(phone.calls.load(Ordering::SeqCst), 1);
    let (s, _, phone) = service(true, Delivery::Failed);
    assert_eq!(send(&s, None, "Disk almost full", 0)["error"], "failed");
    assert_eq!(send(&s, None, "Disk almost full", 1)["error"], "too_soon");
    assert_eq!(
        send(&s, None, "Disk almost full", MIN_GAP_MS)["error"],
        "failed"
    );
    assert_eq!(phone.calls.load(Ordering::SeqCst), 2);
}

#[test]
fn owner_only_socket_round_trip() {
    use std::os::unix::fs::PermissionsExt;
    let t = crate::platform::private_fs::testdir::TempDir::new();
    let (s, gate, phone) = service(true, Delivery::Confirmed);
    let guard = super::serve(&t.0, Arc::new(s)).unwrap();
    let path = t.0.join(super::service::SOCKET_NAME);
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "owner only");
    let check = super::service::request(&path, &json!({"op": "check"})).unwrap();
    assert_eq!(super::cli::check_outcome(&check).0, super::cli::Exit::Ok);
    let sent = super::service::request(
        &path,
        &json!({"op": "send", "source": "CI", "kind": "info", "text": "Build passed"}),
    )
    .unwrap();
    assert_eq!(sent["delivery"], "accepted");
    assert_eq!(phone.calls.load(Ordering::SeqCst), 1);
    gate.0.store(false, Ordering::SeqCst);
    let off = super::service::request(&path, &json!({"op": "check"})).unwrap();
    assert_eq!(
        super::cli::check_outcome(&off).0,
        super::cli::Exit::Unavailable
    );
    drop(guard);
    assert!(!path.exists(), "removed when the worker stops");
    assert!(super::service::request(&path, &json!({"op": "check"})).is_err());
}

#[test]
fn quiet_hours_hold_back_all_but_alerts_and_the_cap_is_adjustable() {
    let (s, gate, phone) = service(true, Delivery::Confirmed);
    // A one-minute quiet window around the local minute of time 0.
    let minute = crate::platform::local_time::LocalTime::at(0)
        .expect("local time")
        .minute;
    *lock(&gate.1) = Policy {
        hourly_cap: 1,
        quiet: Some((minute, (minute + 1) % 1440)),
    };
    assert_eq!(send(&s, None, "Disk fine", 0)["error"], "quiet");
    let alert = |text: &str, now: u64| {
        let line = serde_json::to_vec(
            &json!({"op": "send", "source": "Disk", "kind": "alert", "text": text}),
        )
        .unwrap();
        s.handle(&line, now)
    };
    assert_eq!(alert("Disk almost full", 0)["delivery"], "accepted");
    assert!(lock(&phone.sent)[0].starts_with("Disk　告警\n\n"));
    // A cap of one per hour.
    assert_eq!(alert("Disk full", MIN_GAP_MS)["error"], "rate_limited");
    // Repeats are combined into the next send of the same notice.
    assert_eq!(alert("Disk almost full", MIN_GAP_MS)["error"], "duplicate");
    assert_eq!(
        alert("Disk almost full", DUPLICATE_MS + WINDOW_MS)["delivery"],
        "accepted"
    );
    assert!(lock(&phone.sent)[1].ends_with("（同样的通知之前又出现了 1 次）"));
}

#[test]
fn quiet_windows_wrap_midnight_and_fail_closed() {
    let p = Policy {
        hourly_cap: 10,
        quiet: Some((22 * 60, 7 * 60)),
    };
    assert!(p.quiet_at(Some(23 * 60)));
    assert!(p.quiet_at(Some(6 * 60)));
    assert!(!p.quiet_at(Some(12 * 60)));
    assert!(p.quiet_at(None));
    assert!(!Policy { quiet: None, ..p }.quiet_at(None));
}

/// Raw alerts that carry a secret or an address in prose, any language,
/// spacing or quoting. All synthetic.
const PROBES: [&str; 38] = [
    "The password is hunter2",
    "the password for the admin account is correcthorse",
    "Password: letmein",
    "PIN 4711",
    "Your code is 123456",
    "Your verification code is 12 34 56.",
    "your code is “482 913”",
    "Login code: '7-7-3-1'",
    "OTP 9081 expires in 5 minutes",
    "{\"密码\": \"abc123\"}",
    "{\"password\" : \"x\"}",
    "DB_PASS=hunter2",
    "export db_pass = s3cr3t",
    "sessionToken: abcd",
    "\"api.key\": \"v1\"",
    "数据库密码是 Pa55word",
    "口令为“Abcd1234”",
    "验证码 1 2 3 4 5 6",
    "您的验证码是：‘384920’，5 分钟内有效",
    "验证码为 ８８２２１１",
    "Ｐａｓｓｗｏｒｄ：ｈｕｎｔｅｒ２",
    "db at 10.0.0.5:5432 is down",
    "host 192.168.1.20 unreachable",
    "peer fe80::1 lost",
    "see example.invalid/path for details",
    "cache.example:6379 timeout",
    "build.local is offline",
    "localhost:8080 refused",
    "备份服务器 10.1.2.3 无响应",
    "token abcd1234 rejected",
    "{\"密码\":\"仅供测试甲\"}",
    "驗證碼：「123456」",
    "您的密碼是 Abcd1234",
    "{\"金鑰\": \"測試值\"}",
    "验证码：\n123456",
    "Your code is\n12\n34",
    "{\"db_pass\":\n\"x\"}",
    "Password: reset",
];

/// Ordinary status text, in both languages, that must still pass.
const BENIGN: [&str; 16] = [
    "Nightly backup finished",
    "备份完成 / Backup finished",
    "支付服务告警：错误率 3.2%，持续 5 分钟",
    "payments: error rate 3.2% for 5 min",
    "API latency p95 850ms (12 requests)",
    "Disk check: 12% free on the backup volume",
    "Password reset failed for 3 users",
    "密码错误次数过多，已锁定 2 个账号",
    "Token refresh failed 4 times since 12:30",
    "登录失败 12 次 / 12 failed logins",
    "Deploy of v1.2.3 finished at 09:41",
    "Exit code 1 after 37 s",
    "队列积压 1200 条，处理中",
    "payments: error E5003 ×12",
    "Password reset successful",
    "密码错误",
];

#[test]
fn notifications_refuse_secret_prose_codes_and_addresses() {
    for raw in PROBES {
        assert_eq!(
            prepare(None, raw.as_bytes()),
            Err(Reject::Sensitive),
            "{raw}"
        );
    }
    for raw in BENIGN {
        assert!(prepare(Some("Monitor"), raw.as_bytes()).is_ok(), "{raw}");
    }
}

/// `--dry-run` and the worker give the same verdict for every probe: both
/// run `prepare`, and the worker never trusts the client's check.
#[test]
fn the_worker_and_the_dry_run_agree() {
    let (s, _, phone) = service(true, Delivery::Confirmed);
    let mut now = 0;
    for raw in PROBES.iter().chain(BENIGN.iter()) {
        now += 20 * MIN_GAP_MS;
        let dry = prepare(None, raw.as_bytes()).map_err(Reject::code);
        let worker = send(&s, None, raw, now);
        match dry {
            Ok(_) => assert_eq!(worker["ok"], true, "{raw}"),
            Err(code) => assert_eq!(worker["error"], code, "{raw}"),
        }
    }
    assert_eq!(phone.calls.load(Ordering::SeqCst), BENIGN.len());
}

#[test]
fn the_fields_template_accepts_only_its_four_fields() {
    use super::fields::compose;
    assert_eq!(
        compose(b"service=payments\nseverity=error\ncode=E5003\ncount=12\n").as_deref(),
        Ok("payments: error E5003 ×12")
    );
    assert_eq!(
        compose("severity=warning\nservice=备份\n".as_bytes()).as_deref(),
        Ok("备份: warning")
    );
    let line = compose(b"service=api\nseverity=critical\ncode=503").unwrap();
    assert!(prepare(Some("Monitor"), line.as_bytes()).is_ok());
    for bad in [
        &b"service=payments"[..],
        b"severity=error",
        b"service=payments\nseverity=urgent",
        b"service=payments\nseverity=error\nnote=hi",
        b"service=payments\nseverity=error\nseverity=info",
        b"service=payments\nseverity=error\ncode=123456",
        b"service=payments\nseverity=error\ncode=e5003",
        b"service=payments\nseverity=error\ncode=E5003 extra",
        b"service=payments\nseverity=error\ncount=-1",
        b"service=payments\nseverity=error\ncount=99999999",
        b"service=/tmp/x\nseverity=error",
        b"service=payments\nseverity=error\npassword=hunter2",
        b"payments error",
    ] {
        assert_eq!(
            compose(bad),
            Err(Reject::Fields),
            "{}",
            String::from_utf8_lossy(bad)
        );
    }
}
