use super::account::Account;
use super::http::{base_info, business_ok, hardened_http, positive_u64, with_ilink_headers};
use crate::platform;
use reqwest::header::AUTHORIZATION;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

const MAX_POLL_BODY: u64 = 8 << 20;
const MAX_SEND_BODY: u64 = 64 << 10;
const SEND_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    Confirmed,
    Uncertain,
    Failed,
}

impl Delivery {
    pub fn label(self) -> &'static str {
        match self {
            Delivery::Confirmed => "confirmed",
            Delivery::Uncertain => "uncertain",
            Delivery::Failed => "failed",
        }
    }
}

pub enum PollError {
    Timeout,
    Transient,
    Business,
    Rejected,
}

pub struct Updates {
    pub cursor: Option<String>,
    pub msgs: Vec<Value>,
}

pub(super) enum PostError {
    Local,
    Timeout,
    Transport,
    Status(u16),
    Body,
}

#[derive(Clone)]
pub struct Client {
    pub(super) http: reqwest::blocking::Client,
    account: Arc<Account>,
}

impl Client {
    pub fn new(account: Arc<Account>) -> Result<Client, &'static str> {
        Ok(Client {
            http: hardened_http()?,
            account,
        })
    }

    pub fn account(&self) -> &Account {
        &self.account
    }

    pub(super) fn post(
        &self,
        path: &str,
        body: &Value,
        timeout: Duration,
        limit: u64,
    ) -> Result<Value, PostError> {
        let auth = self.account.authorization().map_err(|_| PostError::Local)?;
        // Checked again right before a token goes out.
        let base = self.account.api_base();
        if super::hosts::normalized_origin(base).as_deref() != Some(base) {
            return Err(PostError::Local);
        }
        let req = self.http.post(format!("{base}{path}")).timeout(timeout);
        let resp = with_ilink_headers(req)
            .map_err(|_| PostError::Local)?
            .header(AUTHORIZATION, auth)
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

    /// One long poll. Reads are safe to repeat; the caller handles backoff.
    pub fn poll(&self, cursor: &str, timeout: Duration) -> Result<Updates, PollError> {
        let body = json!({ "get_updates_buf": cursor, "base_info": base_info() });
        let v = match self.post("/ilink/bot/getupdates", &body, timeout, MAX_POLL_BODY) {
            Ok(v) => v,
            Err(PostError::Timeout) => return Err(PollError::Timeout),
            Err(PostError::Status(401 | 403)) => return Err(PollError::Rejected),
            Err(_) => return Err(PollError::Transient),
        };
        parse_updates(v)
    }

    /// Sends one text to the owner in the given context. Never retried.
    pub fn send(&self, context: &str, text: &str) -> Delivery {
        self.send_item(context, json!({"type": 1, "text_item": {"text": text}}))
    }

    pub(super) fn send_item(&self, context: &str, item: Value) -> Delivery {
        if context.trim().is_empty() {
            return Delivery::Failed;
        }
        let Some(mut msg) = self.message(item) else {
            return Delivery::Failed;
        };
        msg["context_token"] = Value::String(context.to_owned());
        self.deliver(msg)
    }

    /// One local notification text to the paired owner, without a reply
    /// context. Used by opt-in notifications and daily task reports.
    /// Direct replies always go through `send`. Never retried. The server may accept a
    /// message without context and still not show it, so even `Confirmed`
    /// is not proof of receipt.
    pub fn send_notification(&self, text: &str) -> Delivery {
        if text.trim().is_empty() {
            return Delivery::Failed;
        }
        match self.message(json!({"type": 1, "text_item": {"text": text}})) {
            Some(msg) => self.deliver(msg),
            None => Delivery::Failed,
        }
    }

    /// A text message to the bound owner only.
    fn message(&self, item: Value) -> Option<Value> {
        let id = platform::random::<8>().ok()?;
        Some(json!({
            "from_user_id": "",
            "to_user_id": self.account.owner,
            "client_id": format!("wx2gpt-{}", platform::hex(&id)),
            "message_type": 2,
            "message_state": 2,
            "item_list": [item]
        }))
    }

    fn deliver(&self, msg: Value) -> Delivery {
        let body = json!({ "base_info": base_info(), "msg": msg });
        match self.post("/ilink/bot/sendmessage", &body, SEND_TIMEOUT, MAX_SEND_BODY) {
            Err(PostError::Local) => Delivery::Failed,
            Err(PostError::Status(c)) if (400..500).contains(&c) => Delivery::Failed,
            Err(_) => Delivery::Uncertain,
            Ok(v) if !business_ok(&v) => Delivery::Failed,
            Ok(v) if positive_u64(v.get("message_id")).is_some() => Delivery::Confirmed,
            Ok(_) => Delivery::Uncertain,
        }
    }
}

/// Reject malformed batches before advancing the cursor. The server may
/// omit an empty message list on an otherwise successful long poll.
fn parse_updates(mut value: Value) -> Result<Updates, PollError> {
    if !business_ok(&value) {
        return Err(PollError::Business);
    }
    let cursor = match value["get_updates_buf"].take() {
        Value::Null => None,
        Value::String(s) => (!s.trim().is_empty()).then_some(s),
        _ => return Err(PollError::Transient),
    };
    let msgs = match value["msgs"].take() {
        Value::Array(batch) if batch.iter().all(Value::is_object) => batch,
        Value::Null if cursor.is_some() || value["ret"] == 0 || value["errcode"] == 0 => Vec::new(),
        _ => return Err(PollError::Transient),
    };
    Ok(Updates { cursor, msgs })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_messages_target_only_the_owner_without_context() {
        let account = Account::new(
            "b-im-bot".into(),
            "o@im.wechat".into(),
            "fixture".into(),
            String::new(),
        )
        .unwrap();
        let client = Client::new(Arc::new(account)).unwrap();
        let msg = client
            .message(json!({"type": 1, "text_item": {"text": "x"}}))
            .unwrap();
        assert_eq!(msg["to_user_id"], "o@im.wechat");
        assert!(msg.get("context_token").is_none());
        // Normal replies still require a context and never go out without one.
        assert_eq!(client.send(" ", "x"), Delivery::Failed);
        assert_eq!(client.send_notification(" \n "), Delivery::Failed);
    }

    #[test]
    fn malformed_batches_cannot_advance_the_cursor() {
        for bad in [
            json!({}),
            json!({"msgs":"bad","get_updates_buf":"next"}),
            json!({"msgs":[{}, null],"get_updates_buf":"next"}),
            json!({"msgs":[],"get_updates_buf":[]}),
        ] {
            assert!(matches!(parse_updates(bad), Err(PollError::Transient)));
        }
        for good in [
            json!({"ret":0}),
            json!({"msgs":[]}),
            json!({"get_updates_buf":"next"}),
        ] {
            assert!(parse_updates(good).is_ok());
        }
    }
}
