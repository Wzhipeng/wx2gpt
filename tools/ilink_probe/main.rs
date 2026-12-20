//! Standalone operator diagnostic. Never launched by the desktop app.
mod codex;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wx2gpt::platform::{self, private_fs::BindingLock};
use wx2gpt::wechat::{self, checkpoint, Client, Delivery, PollError};

const POLL_WINDOW: Duration = Duration::from_secs(240);

type R<T> = Result<T, &'static str>;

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
            if !platform::canonical_uuid(a) || !platform::canonical_uuid(b) || a == b {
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
    let account = wechat::load_account()?;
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
    let challenge = platform::hex(&platform::random::<8>()?);
    let expected = format!("{prefix}-{challenge}");
    let _lock = BindingLock::acquire(&checkpoint::account_tag(&account.bot))?;
    let client = Client::new(Arc::new(account))?;
    println!("READY {expected}");
    let deadline = Instant::now() + POLL_WINDOW;
    let Some(context) = wait_for_challenge(&client, &expected, deadline)? else {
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
    let outcome = client.send(&context, &text);
    println!("SEND_{}", outcome.label().to_ascii_uppercase());
    Ok(if outcome == Delivery::Confirmed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(4)
    })
}

fn matching_context(batch: Vec<(String, wechat::Inbound)>, expected: &str) -> Option<String> {
    batch
        .into_iter()
        .map(|(_, msg)| msg)
        .find(|msg| !msg.oversize && platform::ct_eq(&msg.text, expected))
        .map(|msg| msg.context)
}

fn wait_for_challenge(client: &Client, expected: &str, deadline: Instant) -> R<Option<String>> {
    let account = client.account();
    let mut cursor = account.initial_cursor.clone();
    let started = platform::now_ms();
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now());
        let updates = match client.poll(&cursor, left.min(Duration::from_secs(60))) {
            Ok(v) => v,
            Err(PollError::Timeout) => continue,
            Err(_) => return Err("poll failed"),
        };
        let now = platform::now_ms();
        if now < started || now - started >= POLL_WINDOW.as_millis() as u64 {
            break;
        }
        let batch = wechat::select_new(
            &updates.msgs,
            &account.owner,
            &account.bot,
            &|_| false,
            now,
            started,
        );
        if let Some(ctx) = matching_context(batch, expected) {
            return Ok(Some(ctx));
        }
        if let Some(next) = updates.cursor {
            cursor = next;
        }
        if updates.msgs.is_empty() {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(None)
}
