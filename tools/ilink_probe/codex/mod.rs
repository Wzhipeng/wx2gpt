//! Verify queued delivery in two dedicated operator-created conversations.
#[cfg(test)]
mod tests;
mod verification;

use verification::{fixture_ok, latest_completed, new_turn_verified, queue_empty, turn_ids};
use wx2gpt::codex::{
    input, queue_ack, thread_in_index, turns_params, CallError, Connection, CALL_TIMEOUT,
};
use wx2gpt::platform::{canonical_uuid, hex, random, uuid_v4};

use std::collections::HashSet;
use std::io::{BufRead, Read};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const FIXTURE_CWD: &str = env!("CARGO_MANIFEST_DIR");

const NAME_A: &str = "wx2gpt · \u{9a8c}\u{8bc1} A";
const NAME_B: &str = "wx2gpt · \u{9a8c}\u{8bc1} B";
const SEED_A: &str = "WX-SEED-A";
const SEED_B: &str = "WX-SEED-B";
const CODE_A: &str = "LIME";
const CODE_B: &str = "PLUM";
const OPERATOR_TIMEOUT: Duration = Duration::from_secs(75);
const POLL_WINDOW: Duration = Duration::from_secs(115);
const POLL_INTERVAL: Duration = Duration::from_secs(2);
const MAX_OPERATOR_LINE: u64 = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Steer {
    Accepted,
    Rejected,
    Unknown,
    NotSent,
}

/// Preflight snapshot: anchor turn and known turn ids per thread.
struct Snapshot {
    a_anchor: String,
    a_known: HashSet<String>,
    b_known: HashSet<String>,
}

/// One thread being verified after a queued submission.
struct Target<'a> {
    thread: &'a str,
    anchor: &'a str,
    known: &'a HashSet<String>,
    expected: String,
    done: bool,
}

/// Runs the operator-controlled Codex test and returns the sanitized WeChat reply.
pub fn run(a: &str, b: &str, tag: &str) -> String {
    let abort = |reason| reply_text(tag, None, None, Steer::NotSent, Some(reason));
    let Some(op) = read_operator_turn() else {
        println!("OPERATOR_INPUT_MISSING");
        return abort("OPERATOR_INPUT");
    };
    if !canonical_uuid(&op) || op == a || op == b {
        println!("OPERATOR_INPUT_INVALID");
        return abort("OPERATOR_INPUT");
    }
    println!("OPERATOR_INPUT_OK");
    let Ok(nonce) = random::<4>().map(|r| hex(&r)) else {
        return abort("LOCAL");
    };
    let Ok(app) = Connection::spawn(false) else {
        println!("CODEX_SPAWN_FAILED");
        return abort("CODEX_SPAWN");
    };
    println!("CODEX_READY");
    let snap = match preflight(&app, a, b, &op) {
        Ok(s) => s,
        Err(step) => {
            println!("PREFLIGHT_FAILED {step}");
            return abort("PREFLIGHT");
        }
    };
    println!("PREFLIGHT_OK");

    let steer_b = format!("No tools. Acknowledge WX-STEER-{nonce} in your current response only.");
    let steer = classify_steer(
        app.call(
            "turn/steer",
            json!({ "threadId": b, "expectedTurnId": op, "input": input(&steer_b) }),
            CALL_TIMEOUT,
        ),
        &op,
    );
    println!("B_STEER_{}", steer_label(steer));

    let b_queued = queue(&app, b, &code_prompt('B', &nonce));
    println!(
        "{}",
        if b_queued {
            "B_QUEUED"
        } else {
            "B_QUEUE_FAILED"
        }
    );
    let a_queued = queue(&app, a, &code_prompt('A', &nonce));
    println!(
        "{}",
        if a_queued {
            "A_QUEUED"
        } else {
            "A_QUEUE_FAILED"
        }
    );

    let mut targets = [
        Target {
            thread: a,
            anchor: &snap.a_anchor,
            known: &snap.a_known,
            expected: marker('A', CODE_A, &nonce),
            done: !a_queued,
        },
        Target {
            thread: b,
            anchor: &op,
            known: &snap.b_known,
            expected: marker('B', CODE_B, &nonce),
            done: !b_queued,
        },
    ];
    let mut verified = [false, false];
    poll(&app, &mut targets, &mut verified);
    println!(
        "{}",
        if verified[0] {
            "A_VERIFIED"
        } else {
            "A_UNVERIFIED"
        }
    );
    println!(
        "{}",
        if verified[1] {
            "B_VERIFIED"
        } else {
            "B_UNVERIFIED"
        }
    );
    let a_marker = verified[0].then(|| marker('A', CODE_A, &nonce));
    let b_marker = verified[1].then(|| marker('B', CODE_B, &nonce));
    reply_text(tag, a_marker.as_deref(), b_marker.as_deref(), steer, None)
}

fn read_operator_turn() -> Option<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let ok = std::io::stdin()
            .lock()
            .take(MAX_OPERATOR_LINE)
            .read_line(&mut line)
            .is_ok();
        let _ = tx.send(ok.then_some(line));
    });
    rx.recv_timeout(OPERATOR_TIMEOUT)
        .ok()
        .flatten()
        .map(|l| l.trim().to_owned())
}

/// Read-only checks before any mutation.
fn preflight(app: &Connection, a: &str, b: &str, op: &str) -> Result<Snapshot, &'static str> {
    let ra = app
        .call("thread/read", json!({ "threadId": a }), CALL_TIMEOUT)
        .map_err(|_| "read")?;
    let rb = app
        .call("thread/read", json!({ "threadId": b }), CALL_TIMEOUT)
        .map_err(|_| "read")?;
    if !fixture_ok(&ra, a, NAME_A, SEED_A) || !fixture_ok(&rb, b, NAME_B, SEED_B) {
        return Err("fixture");
    }
    for id in [a, b] {
        if !thread_in_index(app, id, FIXTURE_CWD).map_err(|_| "index")? {
            return Err("index");
        }
        let q = app
            .call("thread/queue/list", json!({ "threadId": id }), CALL_TIMEOUT)
            .map_err(|_| "queue")?;
        if !queue_empty(&q) {
            return Err("queue");
        }
    }
    let la = app
        .call("thread/turns/list", turns_params(a), CALL_TIMEOUT)
        .map_err(|_| "turns")?;
    let a_anchor = latest_completed(&la).ok_or("a_state")?.to_owned();
    if a_anchor == op {
        return Err("a_state");
    }
    let a_known = turn_ids(&la).ok_or("turns")?;
    let lb = app
        .call("thread/turns/list", turns_params(b), CALL_TIMEOUT)
        .map_err(|_| "turns")?;
    let b_known = turn_ids(&lb).ok_or("turns")?;
    Ok(Snapshot {
        a_anchor,
        a_known,
        b_known,
    })
}

/// One queued submission with a fresh client message id. Never retried.
fn queue(app: &Connection, thread: &str, text: &str) -> bool {
    let Ok(client_id) = uuid_v4() else {
        return false;
    };
    let params =
        json!({ "threadId": thread, "clientUserMessageId": client_id, "input": input(text) });
    app.call("thread/queue/add", params, CALL_TIMEOUT)
        .is_ok_and(|r| queue_ack(&r))
}

fn poll(app: &Connection, targets: &mut [Target], verified: &mut [bool]) {
    let deadline = Instant::now() + POLL_WINDOW;
    while targets.iter().any(|t| !t.done) && Instant::now() < deadline {
        thread::sleep(POLL_INTERVAL);
        if app.is_closed() {
            println!("CODEX_CLOSED");
            return;
        }
        println!("POLL");
        for (t, ok) in targets.iter_mut().zip(verified.iter_mut()) {
            if t.done {
                continue;
            }
            match app.call("thread/turns/list", turns_params(t.thread), CALL_TIMEOUT) {
                Ok(list) if new_turn_verified(&list, t.anchor, t.known, &t.expected) => {
                    *ok = true;
                    t.done = true;
                }
                Ok(_) | Err(CallError::Rpc) | Err(CallError::Timeout) => {}
                Err(CallError::Closed) => {
                    println!("CODEX_CLOSED");
                    return;
                }
            }
        }
    }
}

fn code_prompt(label: char, nonce: &str) -> String {
    format!(
        "No tools. Return exactly WX-{label}-CODE-{nonce} replacing CODE with the four-letter code assigned in the very first prompt of this chat."
    )
}

fn marker(label: char, code: &str, nonce: &str) -> String {
    format!("WX-{label}-{code}-{nonce}")
}

fn steer_label(s: Steer) -> &'static str {
    match s {
        Steer::Accepted => "ACCEPTED",
        Steer::Rejected => "REJECTED",
        Steer::Unknown => "UNKNOWN",
        Steer::NotSent => "NOT_SENT",
    }
}

fn classify_steer(r: Result<Value, CallError>, expected_turn: &str) -> Steer {
    match r {
        Ok(v) if v.get("turnId").and_then(Value::as_str) == Some(expected_turn) => Steer::Accepted,
        Err(CallError::Rpc) => Steer::Rejected,
        _ => Steer::Unknown,
    }
}

fn reply_text(
    tag: &str,
    a: Option<&str>,
    b: Option<&str>,
    steer: Steer,
    abort: Option<&str>,
) -> String {
    let mut out = format!(
        "wx-codex-{tag} {} {} B_STEER_{}",
        a.unwrap_or("A-unverified"),
        b.unwrap_or("B-unverified"),
        steer_label(steer)
    );
    if let Some(reason) = abort {
        out.push_str(" ABORTED_");
        out.push_str(reason);
    }
    out
}
