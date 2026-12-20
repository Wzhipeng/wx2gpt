//! Standalone operator diagnostic. Never launched by the desktop app.
mod account;
mod challenge;
mod codex;
#[cfg(test)]
mod tests;
mod transport;

use serde_json::Value;
use std::io::Write;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use account::load_account;
use transport::{client, send_reply, wait_for_challenge};

const BASE: &str = "https://ilinkai.weixin.qq.com";
const POLL_WINDOW: Duration = Duration::from_secs(240);

type R<T> = Result<T, &'static str>;

struct Account {
    bot: String,
    owner: String,
    token: String,
    cursor: String,
}

enum Mode {
    Offline,
    Echo,
    Codex { a: String, b: String },
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = match args.as_slice() {
        [] => Mode::Offline,
        [l] if l == "--live" => Mode::Echo,
        [l, c, a, b] if l == "--live" && c == "--codex-test" => {
            if !codex::canonical_uuid(a) || !codex::canonical_uuid(b) || a == b {
                println!("ERROR thread ids must be distinct canonical UUIDs");
                return ExitCode::from(2);
            }
            Mode::Codex {
                a: a.clone(),
                b: b.clone(),
            }
        }
        _ => {
            println!("ERROR usage: ilink_probe [--live [--codex-test <a-thread> <b-thread>]]");
            return ExitCode::from(2);
        }
    };
    match run(mode) {
        Ok(code) => code,
        Err(e) => {
            println!("ERROR {e}");
            ExitCode::from(1)
        }
    }
}

fn run(mode: Mode) -> R<ExitCode> {
    let account = load_account()?;
    let codex_threads = match mode {
        Mode::Offline => {
            println!("CONFIG_OK offline; pass --live to poll");
            return Ok(ExitCode::SUCCESS);
        }
        Mode::Echo => None,
        Mode::Codex { a, b } => Some((a, b)),
    };
    let prefix = if codex_threads.is_some() {
        "wx-codex"
    } else {
        "wx2gpt"
    };
    let challenge = hex(&random::<4>()?);
    let expected = format!("{prefix}-{challenge}");
    let client = client()?;
    println!("READY {expected}");
    let deadline = Instant::now() + POLL_WINDOW;
    let Some(context) = wait_for_challenge(&client, &account, &expected, deadline)? else {
        println!("TIMEOUT");
        return Ok(ExitCode::from(3));
    };
    if Instant::now() >= deadline {
        println!("TIMEOUT deadline passed before reply; nothing sent");
        return Ok(ExitCode::from(3));
    }
    let text = match codex_threads {
        None => format!("wx2gpt-rust-ok-{challenge}"),
        Some((a, b)) => {
            println!("MATCHED");
            let _ = std::io::stdout().flush();
            codex::run(&a, &b, &challenge)
        }
    };
    let outcome = send_reply(&client, &account, &context, &text);
    println!("{outcome}");
    Ok(if outcome == "SENT_CONFIRMED" {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(4)
    })
}

fn str_at<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

fn nonempty(v: &Value, key: &str) -> Option<String> {
    str_at(v, key)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
}

fn random<const N: usize>() -> R<[u8; N]> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| "random source unavailable")?;
    Ok(buf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
