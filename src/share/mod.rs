//! One local offer, one freshly validated owner reply, one send per item.
//! No gateway, Codex session, on-disk outbox, context cache or listening port.

mod bundle;
#[cfg(test)]
mod tests;

use crate::platform::{self, private_fs::BindingLock};
use crate::wechat::{self, checkpoint, Account, Client, Delivery, Inbound, PollError};
use bundle::Bundle;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(300);

pub fn run(binding: &str, files: &[&str]) -> Result<(), String> {
    let bundle = Bundle::read(files)?;
    match binding {
        "--legacy" => offer(Arc::new(wechat::load_account()?), bundle).map_err(str::to_owned),
        #[cfg(target_os = "macos")]
        "--desktop" => {
            use crate::desktop::{Keychain, ProfileStore};
            let profile = ProfileStore::open()?;
            let _lock = profile
                .app_lock()
                .map_err(|_| "quit the menu bar app before sharing")?;
            offer(profile.worker_setup(&Keychain)?.account, bundle).map_err(str::to_owned)
        }
        _ => Err("choose --desktop or --legacy explicitly".into()),
    }
}

fn matching_request(batch: Vec<(String, Inbound)>, expected: &str) -> Option<Inbound> {
    batch
        .into_iter()
        .map(|(_, m)| m)
        .find(|m| !m.oversize && platform::ct_eq(&m.text, expected))
}

fn wait_for_owner(client: &Client, expected: &str) -> Result<Inbound, &'static str> {
    let account = client.account();
    let mut cursor = account.initial_cursor.clone();
    let started = platform::now_ms();
    let deadline = Instant::now() + LIFETIME;
    println!("Within 5 minutes, send this exact message to the paired bot:\n{expected}");
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_secs(1) {
            break;
        }
        let updates = match client.poll(&cursor, remaining.min(Duration::from_secs(40))) {
            Ok(updates) => updates,
            Err(PollError::Timeout) => continue,
            Err(PollError::Transient) => return Err("WeChat poll unavailable"),
            Err(PollError::Business | PollError::Rejected) => {
                return Err("WeChat rejected polling")
            }
        };
        if Instant::now() >= deadline
            || platform::now_ms().saturating_sub(started) >= LIFETIME.as_millis() as u64
        {
            break;
        }
        let batch = wechat::select_new(
            &updates.msgs,
            &account.owner,
            &account.bot,
            &|_| false,
            platform::now_ms(),
            started,
        );
        if let Some(request) = matching_request(batch, expected) {
            return Ok(request);
        }
        if let Some(next) = updates.cursor {
            cursor = next;
        }
        if updates.msgs.is_empty() {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Err("share expired without a matching owner request")
}

fn offer(account: Arc<Account>, bundle: Bundle) -> Result<(), &'static str> {
    let _lock = BindingLock::acquire(&checkpoint::account_tag(&account.bot))?;
    let client = Client::new(account.clone())?;
    let code = platform::hex(&platform::random::<8>()?);
    let request = wait_for_owner(&client, &format!("/receive {code}"))?;
    // The code is generated once per process and is consumed before any upload.
    let mut all_confirmed = true;
    for item in bundle.items {
        if !wechat::fresh(request.create_ms, platform::now_ms(), 0) {
            return Err("owner request expired, remaining items not sent");
        }
        let label = item.label();
        match item.send(&client, &request.context) {
            Ok(outcome) => {
                println!("SHARE {label} {}", outcome.label());
                all_confirmed &= outcome == Delivery::Confirmed;
            }
            Err(reason) => {
                println!("SHARE {label} failed ({reason})");
                all_confirmed = false;
            }
        }
    }
    if all_confirmed {
        Ok(())
    } else {
        Err("some items lack server confirmation. Check WeChat before sharing again")
    }
}
