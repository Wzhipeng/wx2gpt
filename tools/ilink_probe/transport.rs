use std::io::Read;
use std::time::{Duration, Instant};

use base64::Engine;
use reqwest::blocking::Client;
use reqwest::header::{HeaderValue, AUTHORIZATION};
use serde_json::{json, Value};

use super::challenge::{accept, positive_id};
use super::{hex, random, str_at, Account, BASE, R};

const POLL_REQUEST_MAX: Duration = Duration::from_secs(60);
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

const MAX_POLL_BODY: u64 = 8 << 20;
const MAX_SEND_BODY: u64 = 64 << 10;

enum PostError {
    Local,
    Timeout,
    Transport,
    Status(u16),
    Body,
}

fn base_info() -> Value {
    json!({ "channel_version": "2.4.10", "bot_agent": "wx2gpt/0.1.0" })
}

pub(super) fn client() -> R<Client> {
    Client::builder()
        .use_rustls_tls()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .no_proxy()
        .http1_only()
        .pool_max_idle_per_host(0)
        .connect_timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "http client setup failed")
}

fn post(
    client: &Client,
    token: &str,
    path: &str,
    body: &Value,
    timeout: Duration,
    limit: u64,
) -> Result<Value, PostError> {
    let mut auth =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| PostError::Local)?;
    auth.set_sensitive(true);
    let uin = u32::from_ne_bytes(random::<4>().map_err(|_| PostError::Local)?);
    let uin = base64::engine::general_purpose::STANDARD.encode(uin.to_string());
    let resp = client
        .post(format!("{BASE}{path}"))
        .timeout(timeout)
        .header("AuthorizationType", "ilink_bot_token")
        .header(AUTHORIZATION, auth)
        .header("X-WECHAT-UIN", uin)
        .header("iLink-App-Id", "bot")
        .header("iLink-App-ClientVersion", "132106")
        .json(body)
        .send()
        .map_err(|e| {
            if e.is_timeout() {
                PostError::Timeout
            } else {
                PostError::Transport
            }
        })?;
    let status = resp.status();
    if !status.is_success() {
        return Err(PostError::Status(status.as_u16()));
    }
    if resp.content_length().is_some_and(|n| n > limit) {
        return Err(PostError::Body);
    }
    let mut buf = Vec::new();
    resp.take(limit + 1)
        .read_to_end(&mut buf)
        .map_err(|_| PostError::Body)?;
    if buf.len() as u64 > limit {
        return Err(PostError::Body);
    }
    serde_json::from_slice(&buf).map_err(|_| PostError::Body)
}

pub(super) fn business_ok(v: &Value) -> bool {
    v.is_object()
        && ["ret", "errcode"].iter().all(|k| match v.get(*k) {
            None | Some(Value::Null) => true,
            Some(x) => x.as_i64() == Some(0),
        })
}

pub(super) fn wait_for_challenge(
    client: &Client,
    account: &Account,
    expected: &str,
    deadline: Instant,
) -> R<Option<String>> {
    let mut cursor = account.cursor.clone();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(None);
        }
        let body = json!({ "get_updates_buf": cursor, "base_info": base_info() });
        let resp = match post(
            client,
            &account.token,
            "/ilink/bot/getupdates",
            &body,
            left.min(POLL_REQUEST_MAX),
            MAX_POLL_BODY,
        ) {
            Ok(v) => v,
            Err(PostError::Timeout) => continue,
            Err(PostError::Status(_)) => return Err("poll returned HTTP error status"),
            Err(_) => return Err("poll failed"),
        };
        if !business_ok(&resp) {
            return Err("poll rejected by server");
        }
        if let Some(next) = str_at(&resp, "get_updates_buf").filter(|s| !s.is_empty()) {
            cursor = next.to_owned();
        }
        for msg in resp
            .get("msgs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(context) = accept(msg, &account.owner, &account.bot, expected) {
                return Ok(Some(context));
            }
        }
    }
}

pub(super) fn send_reply(
    client: &Client,
    account: &Account,
    context: &str,
    text: &str,
) -> &'static str {
    let Ok(id) = random::<8>() else {
        return "SEND_FAILED random source unavailable";
    };
    let body = json!({
        "base_info": base_info(),
        "msg": {
            "from_user_id": "",
            "to_user_id": account.owner,
            "client_id": format!("wx2gpt-{}", hex(&id)),
            "message_type": 2,
            "message_state": 2,
            "context_token": context,
            "item_list": [{ "type": 1, "text_item": { "text": text } }]
        }
    });
    match post(
        client,
        &account.token,
        "/ilink/bot/sendmessage",
        &body,
        SEND_TIMEOUT,
        MAX_SEND_BODY,
    ) {
        Err(PostError::Local) => "SEND_FAILED local error before sending",
        Err(PostError::Status(c)) if (400..500).contains(&c) => "SEND_FAILED http client error",
        Err(_) => "SEND_UNCERTAIN verify on handset",
        Ok(v) if !business_ok(&v) => "SEND_FAILED server rejected",
        Ok(v) if positive_id(v.get("message_id")) => "SENT_CONFIRMED",
        Ok(_) => "SENT_UNCERTAIN no valid message_id; verify on handset",
    }
}
