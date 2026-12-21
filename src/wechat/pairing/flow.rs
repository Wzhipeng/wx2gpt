//! The QR status loop as a state machine, without I/O, so every sequence
//! can be tested with fixtures.
//!
//! Rules:
//! - Progress never goes back: a late `wait` after a scan, or a `scaned`
//!   after a code was sent, keeps what the owner already saw.
//! - A verification code travels in exactly one request. If that request
//!   fails in transit it is not sent again; the server asks again if it
//!   still needs one, and the owner is told the code is asked again.
//! - Only `confirmed` with valid credentials ends the loop successfully.
//! - The host changes only to a trusted host the server names, a few
//!   times at most and never back to one already used.
//! - Temporary trouble waits with a capped backoff; the QR deadline is the
//!   driver's.

use std::time::Duration;

use serde_json::Value;

use super::{hosts, parse_status, verify_code_ok, Bad, Confirmed, Fetch, Status};

const MAX_HOPS: usize = 3;
/// Codes asked for before giving up locally, even if the server allows more.
const MAX_CODES: u8 = 5;
const FIRST_DELAY: Duration = Duration::from_secs(1);
const MAX_DELAY: Duration = Duration::from_secs(10);

/// What the owner sees while the code is alive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Waiting,
    Scanned,
    /// The phone shows a code to type on this Mac.
    NeedCode {
        again: bool,
    },
    /// A code was sent; waiting for the phone.
    Verifying,
}

impl Progress {
    fn rank(self) -> u8 {
        match self {
            Progress::Waiting => 0,
            Progress::Scanned => 1,
            Progress::NeedCode { .. } | Progress::Verifying => 2,
        }
    }
}

/// Why pairing stopped, in words the owner can act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The server sent something wx2gpt cannot use.
    Invalid,
    Expired,
    /// Too many codes; WeChat blocks verification for a while.
    Blocked,
    /// This WeChat already has a bot binding.
    AlreadyBound,
    /// The server sent this account to a server wx2gpt does not use.
    Region,
    /// WeChat could not be reached for the whole time.
    Unreachable,
    /// The server refused the request.
    Rejected,
}

/// A stop with a short stage code that is safe to show and report: it
/// names the step, never a host, code, token or response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure {
    pub reason: Reason,
    pub stage: &'static str,
}

impl Failure {
    pub const fn new(reason: Reason, stage: &'static str) -> Failure {
        Failure { reason, stage }
    }
}

pub enum Step {
    /// Poll again, showing this.
    Poll(Progress),
    /// Temporary trouble: wait this long, then poll again. What is shown
    /// stays as it was.
    Delay(Duration),
    /// The owner types a code; then `send_code` and poll again.
    AskCode {
        again: bool,
    },
    Done(Confirmed),
    Fail(Failure),
}

pub struct Flow {
    host: String,
    visited: Vec<String>,
    progress: Progress,
    code_in_flight: bool,
    codes_asked: u8,
    troubles: u32,
}

impl Default for Flow {
    fn default() -> Flow {
        Flow::new()
    }
}

impl Flow {
    pub fn new() -> Flow {
        let host = hosts::default_host().to_owned();
        Flow {
            visited: vec![host.clone()],
            host,
            progress: Progress::Waiting,
            code_in_flight: false,
            codes_asked: 0,
            troubles: 0,
        }
    }

    /// Where the next status poll goes; always a trusted host.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// Takes a typed code for the next poll only. `None` if it is not a
    /// well-formed code or none was asked for.
    pub fn send_code(&mut self, code: &str) -> Option<String> {
        let code = code.trim();
        if !matches!(self.progress, Progress::NeedCode { .. }) || !verify_code_ok(code) {
            return None;
        }
        self.progress = Progress::Verifying;
        self.code_in_flight = true;
        Some(code.to_owned())
    }

    /// How the loop ends when the QR's time is up.
    pub fn out_of_time(&self) -> Failure {
        if self.troubles > 0 {
            Failure::new(Reason::Unreachable, "QR-NET")
        } else {
            Failure::new(Reason::Expired, "QR-EXPIRED")
        }
    }

    fn advance(&mut self, to: Progress) -> Progress {
        if to.rank() > self.progress.rank() {
            self.progress = to;
        }
        self.progress
    }

    fn delay(&mut self) -> Duration {
        self.troubles += 1;
        let factor = 1u32 << (self.troubles - 1).min(4);
        (FIRST_DELAY * factor).min(MAX_DELAY)
    }

    pub fn handle(&mut self, reply: Result<Value, Fetch>) -> Step {
        // A code is used by one request, whatever became of it.
        let code_was_sent = std::mem::take(&mut self.code_in_flight);
        let v = match reply {
            Ok(v) => v,
            Err(Fetch::Timeout) => {
                self.troubles = 0;
                return Step::Poll(self.progress);
            }
            Err(Fetch::Transient) => return Step::Delay(self.delay()),
            Err(Fetch::Rejected) => return Step::Fail(Failure::new(Reason::Rejected, "QR-POLL")),
        };
        self.troubles = 0;
        let status = match parse_status(&v) {
            Ok(s) => s,
            Err(Bad::Response) => return Step::Fail(Failure::new(Reason::Invalid, "QR-POLL")),
            Err(Bad::Result) => return Step::Fail(Failure::new(Reason::Invalid, "QR-RESULT")),
            Err(Bad::Server) => return Step::Fail(Failure::new(Reason::Region, "QR-RESULT")),
        };
        match status {
            Status::Wait => Step::Poll(self.progress),
            Status::Scanned => Step::Poll(self.advance(Progress::Scanned)),
            Status::NeedVerifyCode => {
                if self.codes_asked >= MAX_CODES {
                    return Step::Fail(Failure::new(Reason::Blocked, "QR-CODE"));
                }
                let again = code_was_sent || self.codes_asked > 0;
                self.codes_asked += 1;
                self.progress = Progress::NeedCode { again };
                Step::AskCode { again }
            }
            Status::VerifyBlocked => Step::Fail(Failure::new(Reason::Blocked, "QR-CODE")),
            Status::Expired => Step::Fail(Failure::new(Reason::Expired, "QR-EXPIRED")),
            Status::AlreadyBound => Step::Fail(Failure::new(Reason::AlreadyBound, "QR-BOUND")),
            Status::Redirect(None) => Step::Fail(Failure::new(Reason::Region, "QR-HOST")),
            Status::Redirect(Some(host)) => {
                if self.visited.len() > MAX_HOPS || self.visited.contains(&host) {
                    return Step::Fail(Failure::new(Reason::Region, "QR-HOST"));
                }
                self.visited.push(host.clone());
                self.host = host;
                Step::Poll(self.advance(Progress::Scanned))
            }
            Status::Confirmed(c) => Step::Done(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn status(s: &str) -> Result<Value, Fetch> {
        Ok(json!({ "status": s }))
    }

    fn confirmed() -> Result<Value, Fetch> {
        Ok(
            json!({ "status": "confirmed", "bot_token": "tok.1", "ilink_bot_id": "b@im.bot",
            "ilink_user_id": "owner@im.wechat" }),
        )
    }

    fn redirect(host: &str) -> Result<Value, Fetch> {
        Ok(json!({ "status": "scaned_but_redirect", "redirect_host": host }))
    }

    fn failed(step: Step) -> Failure {
        match step {
            Step::Fail(f) => f,
            _ => panic!("expected a failure"),
        }
    }

    #[test]
    fn a_normal_scan_confirms_once_and_never_goes_back() {
        let mut f = Flow::new();
        assert!(matches!(
            f.handle(status("wait")),
            Step::Poll(Progress::Waiting)
        ));
        assert!(matches!(
            f.handle(status("scaned")),
            Step::Poll(Progress::Scanned)
        ));
        assert!(
            matches!(f.handle(status("wait")), Step::Poll(Progress::Scanned)),
            "a late wait keeps the scan"
        );
        assert!(matches!(f.handle(confirmed()), Step::Done(c) if c.bot == "b-im-bot"));
    }

    #[test]
    fn a_combined_code_request_asks_and_sends_the_code_once() {
        let mut f = Flow::new();
        f.handle(status("scaned"));
        assert!(matches!(
            f.handle(status("confirmed_but_need_verifycode")),
            Step::AskCode { again: false }
        ));
        assert_eq!(f.send_code(" 12ab ").as_deref(), Some("12ab"));
        assert_eq!(f.send_code("12ab"), None, "one code per request");
        assert_eq!(f.progress(), Progress::Verifying);
        assert!(
            matches!(f.handle(status("scaned")), Step::Poll(Progress::Verifying)),
            "not shown as merely scanned while verifying"
        );
        assert!(matches!(f.handle(confirmed()), Step::Done(_)));
    }

    #[test]
    fn a_wrong_code_is_asked_again_and_codes_are_not_replayed() {
        let mut f = Flow::new();
        f.handle(status("need_verifycode"));
        assert!(f.send_code("bad").is_none(), "malformed codes never leave");
        assert!(f.send_code("1234").is_some());
        assert!(matches!(
            f.handle(status("need_verifycode")),
            Step::AskCode { again: true }
        ));
        assert!(f.send_code("5678").is_some());
        // The request with the code failed in transit: it is not resent.
        assert!(matches!(f.handle(Err(Fetch::Transient)), Step::Delay(_)));
        assert!(!f.code_in_flight);
        assert!(matches!(
            f.handle(status("need_verifycode")),
            Step::AskCode { again: true }
        ));
        for _ in 0..2 {
            f.send_code("1111");
            f.handle(status("need_verifycode"));
        }
        f.send_code("2222");
        assert_eq!(
            failed(f.handle(status("need_verifycode"))),
            Failure::new(Reason::Blocked, "QR-CODE"),
            "asked too often"
        );
    }

    #[test]
    fn trouble_backs_off_within_the_deadline_and_recovers() {
        let mut f = Flow::new();
        f.handle(status("scaned"));
        let delays: Vec<Duration> = (0..7)
            .map(|_| match f.handle(Err(Fetch::Transient)) {
                Step::Delay(d) => d,
                _ => panic!("delay"),
            })
            .collect();
        assert_eq!(delays[0], Duration::from_secs(1));
        assert_eq!(delays[3], Duration::from_secs(8));
        assert!(delays.iter().all(|d| *d <= MAX_DELAY));
        assert_eq!(f.progress(), Progress::Scanned, "no downgrade");
        assert_eq!(f.out_of_time(), Failure::new(Reason::Unreachable, "QR-NET"));
        assert!(matches!(
            f.handle(status("wait")),
            Step::Poll(Progress::Scanned)
        ));
        assert_eq!(f.out_of_time(), Failure::new(Reason::Expired, "QR-EXPIRED"));
    }

    #[test]
    fn stops_are_told_apart() {
        let cases = [
            (status("expired"), Reason::Expired),
            (status("verify_code_blocked"), Reason::Blocked),
            (status("binded_redirect"), Reason::AlreadyBound),
            (redirect("evil.example"), Reason::Region),
            (status("mystery"), Reason::Invalid),
            (Ok(json!({ "ret": -1 })), Reason::Invalid),
            (Err(Fetch::Rejected), Reason::Rejected),
        ];
        for (reply, reason) in cases {
            assert_eq!(failed(Flow::new().handle(reply)).reason, reason);
        }
        let mut bad_base = confirmed().unwrap();
        bad_base["baseurl"] = json!("https://evil.example");
        assert_eq!(
            failed(Flow::new().handle(Ok(bad_base))),
            Failure::new(Reason::Region, "QR-RESULT")
        );
        let mut bad_token = confirmed().unwrap();
        bad_token["bot_token"] = json!("");
        assert_eq!(
            failed(Flow::new().handle(Ok(bad_token))),
            Failure::new(Reason::Invalid, "QR-RESULT")
        );
    }

    #[test]
    fn redirects_follow_trusted_hosts_without_loops() {
        let mut f = Flow::new();
        assert!(matches!(
            f.handle(redirect("idc-2.weixin.qq.com")),
            Step::Poll(Progress::Scanned)
        ));
        assert_eq!(f.host(), "idc-2.weixin.qq.com");
        assert_eq!(
            failed(f.handle(redirect("ilinkai.weixin.qq.com"))).stage,
            "QR-HOST",
            "never back to a host already used"
        );
        let mut hops = Flow::new();
        for n in 1..=3 {
            assert!(matches!(
                hops.handle(redirect(&format!("idc-{n}.weixin.qq.com"))),
                Step::Poll(_)
            ));
        }
        assert_eq!(
            failed(hops.handle(redirect("idc-9.weixin.qq.com"))).stage,
            "QR-HOST"
        );
        assert_eq!(
            hops.host(),
            "idc-3.weixin.qq.com",
            "an untrusted step changes nothing"
        );
    }

    #[test]
    fn diagnostics_never_carry_secrets() {
        let mut f = Flow::new();
        f.handle(status("need_verifycode"));
        f.send_code("9876");
        let mut v = confirmed().unwrap();
        v["baseurl"] = json!("https://evil.example/9876");
        let shown = format!("{:?}", failed(f.handle(Ok(v))));
        for secret in ["9876", "evil", "tok", "owner"] {
            assert!(!shown.contains(secret), "{shown}");
        }
    }
}
