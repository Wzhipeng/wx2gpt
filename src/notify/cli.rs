//! `wx2gpt notify`: hands one filtered text from stdin to the running app.
//! Prints fixed status words only, never the text, the source or any
//! identifier, and uses exit codes that automation can act on. It never
//! retries. `--check` and `--dry-run` never reach the network.

use std::io::{IsTerminal, Read};
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::{json, Value};

use super::message::{self, Kind, Reject};
use super::service::{self, Failure};
use crate::desktop::ProfileStore;

pub const USAGE: &str = "usage:
  wx2gpt notify --stdin [--source LABEL] [--kind info|alert|recovered] [--fields] [--dry-run]
  wx2gpt notify --check

Sends one short text from stdin to your own paired WeChat as a local notice,
headed by its source and kind, e.g. \"Backup  alert\".
Needs Local notifications on in wx2gpt Settings and wx2gpt running.
--source   a short plain label, e.g. Backup or 备份 (letters, digits, space, - _ .)
--kind     info (default), alert (passes quiet hours) or recovered
--fields   stdin holds only service=, severity=, code= and count= lines
           (strict template; nothing free-form is sent)
--dry-run  check the text and availability; send nothing
--check    check availability only; read and send nothing

exit status:
  0  accepted by the WeChat server (not proof it was shown), or check passed
  2  usage error or unusable input (empty, too large, control characters)
  3  refused: the text may contain a credential, link, path or identifier
  4  unavailable: not paired, notifications off or wx2gpt not running
  5  suppressed: duplicate, quiet hours or rate limit; nothing was sent
  6  unknown: the send may or may not have happened; do not retry
  7  failed: WeChat rejected the send";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Ok = 0,
    Usage = 2,
    Refused = 3,
    Unavailable = 4,
    Suppressed = 5,
    Unknown = 6,
    Failed = 7,
}

type Outcome = (Exit, &'static str);

const NOT_PAIRED: Outcome = (Exit::Unavailable, "NOTIFY_UNAVAILABLE not paired");
const OFF: Outcome = (
    Exit::Unavailable,
    "NOTIFY_UNAVAILABLE notifications are off in wx2gpt Settings",
);
const NOT_RUNNING: Outcome = (
    Exit::Unavailable,
    "NOTIFY_UNAVAILABLE wx2gpt is not running",
);
const UNKNOWN: Outcome = (Exit::Unknown, "NOTIFY_UNKNOWN do not retry");

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Check,
    Send {
        source: Option<String>,
        kind: Kind,
        fields: bool,
        dry_run: bool,
    },
}

fn parse(args: &[&str]) -> Option<Mode> {
    if args == ["--check"] {
        return Some(Mode::Check);
    }
    let (mut stdin, mut dry_run, mut fields, mut source, mut kind) =
        (false, false, false, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match *arg {
            "--stdin" if !stdin => stdin = true,
            "--dry-run" if !dry_run => dry_run = true,
            "--fields" if !fields => fields = true,
            "--source" if source.is_none() => source = Some((*it.next()?).to_owned()),
            "--kind" if kind.is_none() => kind = Some(Kind::from_code(it.next()?)?),
            other => {
                if let Some(value) = other.strip_prefix("--source=").filter(|_| source.is_none()) {
                    source = Some(value.to_owned());
                } else if let Some(value) = other.strip_prefix("--kind=").filter(|_| kind.is_none())
                {
                    kind = Some(Kind::from_code(value)?);
                } else {
                    return None;
                }
            }
        }
    }
    stdin.then_some(Mode::Send {
        source,
        kind: kind.unwrap_or_default(),
        fields,
        dry_run,
    })
}

pub(super) fn reject_exit(reject: Reject) -> Exit {
    match reject {
        Reject::Sensitive => Exit::Refused,
        _ => Exit::Usage,
    }
}

/// Errors shared by both request kinds. Only fixed codes are matched.
fn refusal(resp: &Value) -> Option<Outcome> {
    if resp["ok"] != false {
        return None;
    }
    Some(match resp["error"].as_str().unwrap_or_default() {
        "off" => OFF,
        "duplicate" => (Exit::Suppressed, "NOTIFY_SUPPRESSED duplicate"),
        "too_soon" => (
            Exit::Suppressed,
            "NOTIFY_SUPPRESSED too soon after the last one",
        ),
        "rate_limited" => (Exit::Suppressed, "NOTIFY_SUPPRESSED hourly limit"),
        "quiet" => (Exit::Suppressed, "NOTIFY_SUPPRESSED quiet hours"),
        "busy" => (Exit::Suppressed, "NOTIFY_SUPPRESSED busy"),
        "failed" => (Exit::Failed, "NOTIFY_FAILED"),
        "bad_request" => (Exit::Usage, "NOTIFY_INVALID"),
        code => match service::reject_of(code) {
            Some(r) => (reject_exit(r), "NOTIFY_INVALID"),
            None => UNKNOWN,
        },
    })
}

/// A check passes only on exactly `{"ok":true}`.
pub(super) fn check_outcome(resp: &Value) -> Outcome {
    if let Some(refused) = refusal(resp) {
        return match refused.0 {
            Exit::Unavailable => refused,
            _ => NOT_RUNNING,
        };
    }
    match resp.as_object() {
        Some(map) if map.len() == 1 && resp["ok"] == true => (Exit::Ok, "NOTIFY_AVAILABLE"),
        _ => NOT_RUNNING,
    }
}

/// A send succeeds only on `"delivery":"accepted"`. Anything else that is
/// not a known refusal may have been sent: unknown, do not retry.
pub(super) fn send_outcome(resp: &Value) -> Outcome {
    if let Some(refused) = refusal(resp) {
        return refused;
    }
    match (resp["ok"].as_bool(), resp["delivery"].as_str()) {
        (Some(true), Some("accepted")) => (Exit::Ok, "NOTIFY_ACCEPTED not proof it was shown"),
        _ => UNKNOWN,
    }
}

fn failure(reason: Failure) -> Outcome {
    match reason {
        Failure::NotRunning => NOT_RUNNING,
        Failure::Unsafe => (Exit::Unavailable, "NOTIFY_UNAVAILABLE unsafe socket"),
        Failure::NotSent => (Exit::Unavailable, "NOTIFY_UNAVAILABLE nothing sent"),
        Failure::Unknown => UNKNOWN,
    }
}

fn finish((exit, word): Outcome) -> ExitCode {
    if exit == Exit::Ok {
        println!("{word}");
    } else {
        eprintln!("{word}");
    }
    ExitCode::from(exit as u8)
}

/// Local precheck from desktop.json: not paired, off, or the socket path.
fn local_state() -> Result<PathBuf, Outcome> {
    let store = ProfileStore::open().map_err(|_| OFF)?;
    let profile = store.load().map_err(|_| OFF)?;
    if profile.binding.is_none() {
        return Err(NOT_PAIRED);
    }
    if !profile.notifications {
        return Err(OFF);
    }
    Ok(store.dir().join(service::SOCKET_NAME))
}

/// Local only: desktop.json plus a check request to the worker.
fn available() -> Result<PathBuf, Outcome> {
    let path = local_state()?;
    let resp = service::request(&path, &json!({ "op": "check" })).map_err(|reason| {
        // A check never sends, so a broken answer only means "not available".
        match failure(reason) {
            (Exit::Unknown, _) => NOT_RUNNING,
            other => other,
        }
    })?;
    match check_outcome(&resp) {
        (Exit::Ok, _) => Ok(path),
        other => Err(other),
    }
}

pub fn main(args: &[&str]) -> ExitCode {
    let Some(mode) = parse(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(Exit::Usage as u8);
    };
    let (source, kind, fields, dry_run) = match mode {
        Mode::Check => {
            return finish(match available() {
                Ok(_) => (Exit::Ok, "NOTIFY_AVAILABLE"),
                Err(outcome) => outcome,
            })
        }
        Mode::Send {
            source,
            kind,
            fields,
            dry_run,
        } => (source, kind, fields, dry_run),
    };
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return finish((Exit::Usage, "NOTIFY_INVALID pipe a short text on stdin"));
    }
    let mut raw = Vec::new();
    if stdin
        .lock()
        .take(message::MAX_INPUT as u64 + 1)
        .read_to_end(&mut raw)
        .is_err()
    {
        return finish((Exit::Usage, "NOTIFY_INVALID stdin unreadable"));
    }
    // The template becomes one plain line, which then gets the same checks
    // here and in the worker as any other text.
    if fields {
        match super::fields::compose(&raw) {
            Ok(line) => raw = line.into_bytes(),
            Err(reject) => {
                eprintln!("NOTIFY_INVALID {}", reject.message());
                return ExitCode::from(reject_exit(reject) as u8);
            }
        }
    }
    let notice = match message::prepare(source.as_deref(), &raw) {
        Ok(notice) => notice,
        Err(reject) => {
            eprintln!("NOTIFY_INVALID {}", reject.message());
            return ExitCode::from(reject_exit(reject) as u8);
        }
    };
    if dry_run {
        // Two separate answers: is the text valid, and could it be sent now.
        let size = format!(
            "lines={} chars={}",
            notice.lines(),
            notice.body.iter().map(|l| l.chars().count()).sum::<usize>()
        );
        return match available() {
            Ok(_) => {
                println!("NOTIFY_DRY_RUN text=valid {size} available=yes; nothing sent");
                ExitCode::SUCCESS
            }
            Err((exit, word)) => {
                eprintln!("NOTIFY_DRY_RUN text=valid {size} available=no; nothing sent");
                finish((exit, word))
            }
        };
    }
    let path = match local_state() {
        Ok(path) => path,
        Err(outcome) => return finish(outcome),
    };
    // prepare() accepted it, so it is UTF-8. The worker filters it again.
    let text = String::from_utf8_lossy(&raw);
    let req = json!({ "op": "send", "source": source, "kind": kind.code(), "text": text });
    finish(match service::request(&path, &req) {
        Ok(resp) => send_outcome(&resp),
        Err(reason) => failure(reason),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        assert_eq!(parse(&["--check"]), Some(Mode::Check));
        assert_eq!(
            parse(&["--stdin"]),
            Some(Mode::Send {
                source: None,
                kind: Kind::Info,
                fields: false,
                dry_run: false
            })
        );
        assert_eq!(
            parse(&[
                "--source",
                "Backup",
                "--stdin",
                "--dry-run",
                "--kind",
                "alert"
            ]),
            Some(Mode::Send {
                source: Some("Backup".into()),
                kind: Kind::Alert,
                fields: false,
                dry_run: true
            })
        );
        assert_eq!(
            parse(&["--stdin", "--source=Slack", "--kind=recovered"]),
            Some(Mode::Send {
                source: Some("Slack".into()),
                kind: Kind::Recovered,
                fields: false,
                dry_run: false
            })
        );
        for bad in [
            &[][..],
            &["--source", "Backup"],
            &["--stdin", "--stdin"],
            &["--stdin", "--source"],
            &["--stdin", "--to", "someone"],
            &["--stdin", "hello"],
            &["--check", "--stdin"],
            &["--stdin", "--source", "A", "--source", "B"],
            &["--stdin", "--kind", "urgent"],
            &["--stdin", "--kind", "info", "--kind", "alert"],
            &["--stdin", "--fields", "--fields"],
            &["--fields"],
        ] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn send_responses_map_to_exit_codes() {
        for (resp, exit) in [
            (json!({"ok": true, "delivery": "accepted"}), Exit::Ok),
            // A bare ok is a check answer, never a successful send.
            (json!({"ok": true}), Exit::Unknown),
            (json!({"ok": true, "delivery": "unknown"}), Exit::Unknown),
            (json!({"ok": true, "delivery": "other"}), Exit::Unknown),
            (json!({"ok": "true", "delivery": "accepted"}), Exit::Unknown),
            (json!({"ok": false, "error": "off"}), Exit::Unavailable),
            (json!({"ok": false, "error": "duplicate"}), Exit::Suppressed),
            (json!({"ok": false, "error": "too_soon"}), Exit::Suppressed),
            (
                json!({"ok": false, "error": "rate_limited"}),
                Exit::Suppressed,
            ),
            (json!({"ok": false, "error": "busy"}), Exit::Suppressed),
            (json!({"ok": false, "error": "quiet"}), Exit::Suppressed),
            (json!({"ok": false, "error": "failed"}), Exit::Failed),
            (json!({"ok": false, "error": "sensitive"}), Exit::Refused),
            (json!({"ok": false, "error": "control"}), Exit::Usage),
            (json!({"ok": false, "error": "???"}), Exit::Unknown),
            (json!({"ok": false}), Exit::Unknown),
            (json!({}), Exit::Unknown),
        ] {
            assert_eq!(send_outcome(&resp).0, exit, "{resp}");
        }
        // Malformed or missing answers after the request was written.
        assert_eq!(failure(Failure::Unknown).0, Exit::Unknown);
        assert_eq!(failure(Failure::NotRunning).0, Exit::Unavailable);
    }

    #[test]
    fn check_passes_only_on_a_bare_ok() {
        assert_eq!(check_outcome(&json!({"ok": true})).0, Exit::Ok);
        for resp in [
            json!({"ok": true, "delivery": "accepted"}),
            json!({"ok": false, "error": "off"}),
            json!({"ok": false, "error": "busy"}),
            json!({}),
        ] {
            assert_eq!(check_outcome(&resp).0, Exit::Unavailable, "{resp}");
        }
    }
}
