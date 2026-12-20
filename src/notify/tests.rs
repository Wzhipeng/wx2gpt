use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::json;

use super::limits::{Limiter, Verdict, DUPLICATE_MS, MAX_PER_WINDOW, MIN_GAP_MS, WINDOW_MS};
use super::message::{prepare, source_ok, Reject, MAX_INPUT, MAX_LINES, PREFIX};
use super::service::{Gate, Sender, Service};
use crate::platform::lock;
use crate::wechat::Delivery;

#[test]
fn formats_a_short_prefixed_text() {
    let n = prepare(
        Some("Backup"),
        b"Nightly backup finished\nDuration 12 min\n",
    )
    .unwrap();
    assert_eq!(
        n.text,
        format!("{PREFIX} Backup: Nightly backup finished\nDuration 12 min")
    );
    assert_eq!(n.lines, 2);
    let n = prepare(
        None,
        b"\r\n\n  Build passed  \r\n\n\n\nAll 42 checks green\n\n",
    )
    .unwrap();
    assert_eq!(
        n.text,
        format!("{PREFIX} Build passed\n\nAll 42 checks green")
    );
    assert_eq!(
        prepare(None, "构建完成".as_bytes()).unwrap().text,
        format!("{PREFIX} 构建完成")
    );
    // Emoji presentation selectors are dropped, not rejected.
    assert_eq!(
        prepare(Some("监控"), "⚠\u{FE0F} CPU high".as_bytes())
            .unwrap()
            .text,
        format!("{PREFIX} 监控: ⚠ CPU high")
    );
    // Unicode line and paragraph separators are line breaks.
    assert_eq!(
        prepare(None, "a\u{2028}b\u{2029}c".as_bytes())
            .unwrap()
            .text,
        format!("{PREFIX} a\nb\nc")
    );
}

#[test]
fn limits_lines_and_length() {
    let many: String = (1..=20).map(|i| format!("line {i}\n")).collect();
    let n = prepare(None, many.as_bytes()).unwrap();
    assert_eq!(n.lines, MAX_LINES);
    assert_eq!(n.text.lines().count(), MAX_LINES, "the … line counts");
    assert!(n.text.ends_with("\nline 7\n…"));
    // Exactly eight lines fit without a cut.
    let eight: String = (1..=8).map(|i| format!("line {i}\n")).collect();
    let n = prepare(None, eight.as_bytes()).unwrap();
    assert_eq!(n.text.lines().count(), 8);
    assert!(n.text.ends_with("line 8"));
    let long = "word ".repeat(100);
    let n = prepare(None, long.as_bytes()).unwrap();
    assert!(n.text.chars().count() < 120, "title is clipped");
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
    assert_eq!(l.check(&a, 0), Verdict::Allow);
    l.record(Some(a), 0);
    assert_eq!(l.check(&b, 1000), Verdict::TooSoon);
    assert_eq!(l.check(&a, MIN_GAP_MS), Verdict::Duplicate);
    assert_eq!(l.check(&b, MIN_GAP_MS), Verdict::Allow);
    assert_eq!(l.check(&a, DUPLICATE_MS), Verdict::Allow);
    // A definite failure blocks only by rate, not by text.
    let mut l = Limiter::default();
    l.record(None, 0);
    assert_eq!(l.check(&a, MIN_GAP_MS), Verdict::Allow);
    // Hourly cap, then recovery.
    let mut l = Limiter::default();
    for i in 0..MAX_PER_WINDOW as u64 {
        let d = [i as u8 + 10; 32];
        assert_eq!(l.check(&d, i * MIN_GAP_MS), Verdict::Allow);
        l.record(Some(d), i * MIN_GAP_MS);
    }
    let late = MAX_PER_WINDOW as u64 * MIN_GAP_MS;
    assert_eq!(l.check(&b, late), Verdict::HourlyLimit);
    assert_eq!(l.check(&b, WINDOW_MS + MIN_GAP_MS), Verdict::Allow);
}

struct Switch(AtomicBool);
impl Gate for Switch {
    fn allowed(&self) -> bool {
        self.0.load(Ordering::SeqCst)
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
    let gate = Arc::new(Switch(AtomicBool::new(on)));
    let phone = Arc::new(Phone {
        sent: Mutex::new(Vec::new()),
        calls: AtomicUsize::new(0),
        result,
    });
    (Service::new(gate.clone(), phone.clone()), gate, phone)
}

fn send(s: &Service, source: Option<&str>, text: &str, now: u64) -> serde_json::Value {
    let line = serde_json::to_vec(&json!({"op": "send", "source": source, "text": text})).unwrap();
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
    assert_eq!(
        lock(&phone.sent)[0],
        format!("{PREFIX} Backup: Backup done")
    );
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
        br#"{"op":"send","source":null,"text":"x","to":"someone"}"#,
        br#"{"op":"send","source":1,"text":"x"}"#,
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
        &json!({"op": "send", "source": "CI", "text": "Build passed"}),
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
