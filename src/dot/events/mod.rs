//! Opt-in Dot through OpenAI MCP Events.
//!
//! The desktop worker owns one webhook subscription for event `wx.requested`,
//! bound to the paired WeChat owner. A new subscription needs a one-time
//! activation code shown on the Mac; a refresh must name the same
//! deterministic subscription. Every subscription is verified with a signed
//! challenge before it is used. Each `/dot` request is sent once as a signed
//! event that carries only an opaque request ID and the text; a single
//! `wx_reply` with that ID answers the original WeChat chat. Nothing about
//! the WeChat context or owner leaves this Mac.

mod excerpts;
pub mod mcp;
pub mod webhook;

pub use excerpts::{Excerpt, Excerpts, MAX_EXCERPT_CHARS, MAX_TITLE_CHARS};

use std::fs::{self, Permissions};
use std::io::{BufReader, ErrorKind, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::desktop::Secrets;
use crate::platform::{self, lock, private_fs};

use super::requests::{Sink, MAX_TEXT, TTL_MS};
use crate::platform::ipc::read_bounded_line;
use webhook::{Destination, SendError};

pub const EVENT_NAME: &str = "wx.requested";
pub const SOCKET_NAME: &str = "dot-events.sock";
const STATE_NAME: &str = "dot-events.json";
const MAX_STATE: u64 = 16 << 10;
const REFRESH_SECS: u64 = 24 * 3600;
const MAX_PENDING: usize = 4;
const MAX_SOCKET_CONNS: usize = 4;
const MAX_SOCKET_LINE: u64 = 64 << 10;
const SOCKET_TIMEOUT: Duration = Duration::from_secs(45);

/// Why a Dot request was not handed over. Never retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    NotConnected,
    TooMany,
    /// Dot did not accept it.
    NotAccepted,
    Local,
}

/// JSON-RPC error codes used by events/subscribe.
pub const INVALID_PARAMS: i64 = -32602;
pub const SUBSCRIBE_FAILED: i64 = -32015;

/// The activation code the Mac app handed to this worker, as a SHA-256 hex
/// digest with an expiry. Single use.
static ACTIVATION: Mutex<Option<(String, u64)>> = Mutex::new(None);

pub fn activation_digest(code: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"wx2gpt-dot-activation-v1\0");
    h.update(code.trim().to_ascii_uppercase().as_bytes());
    platform::hex(&h.finalize())
}

/// Installs a new activation digest (from the app over the worker's stdin).
pub fn set_activation(digest: &str, expires_ms: u64) {
    if digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        *lock(&ACTIVATION) = Some((digest.to_ascii_lowercase(), expires_ms));
    }
}

fn take_activation(code: &str, now_ms: u64) -> bool {
    let Some((digest, expires)) = lock(&ACTIVATION).take() else {
        return false;
    };
    now_ms < expires && platform::ct_eq(&digest, &activation_digest(code))
}

/// What the worker needs to run the event service.
pub struct EventsSetup {
    pub owner_tag: String,
    pub secrets: Arc<dyn Secrets + Send + Sync>,
}

/// Fixed status labels for the Mac app. Never addresses, codes or text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DotStatus {
    /// Enabled, no verified subscription yet.
    Waiting,
    Verified,
    Expired,
    /// Dot's endpoint accepted a request (2xx). This alone does not show
    /// that the agent works.
    Accepted,
    /// The agent answered a request with a correlated `wx_reply`.
    CloudReplied,
    /// WeChat confirmed a Dot reply.
    Replied,
    /// A test request from the Mac was accepted (2xx).
    ProbeSent,
    /// The agent answered the test request; nothing went to WeChat.
    ProbeOk,
    /// The test request was refused, or no answer came in time.
    ProbeFailed,
    /// Could not remove a previous subscription during manual recovery.
    ReconnectFailed,
}

impl DotStatus {
    pub fn label(self) -> &'static str {
        match self {
            DotStatus::Waiting => "waiting",
            DotStatus::Verified => "verified",
            DotStatus::Expired => "expired",
            DotStatus::Accepted => "accepted",
            DotStatus::CloudReplied => "cloud-replied",
            DotStatus::Replied => "replied",
            DotStatus::ProbeSent => "probe-sent",
            DotStatus::ProbeOk => "probe-ok",
            DotStatus::ProbeFailed => "probe-failed",
            DotStatus::ReconnectFailed => "reconnect-failed",
        }
    }
}

fn report(status: DotStatus) {
    println!("DOT {}", status.label());
}

/// A connection test asked for on the Mac (`DOT-PROBE` on the worker's
/// stdin), picked up by the gateway's next sweep.
static PROBE_ASKED: AtomicBool = AtomicBool::new(false);

pub fn ask_probe() {
    PROBE_ASKED.store(true, Ordering::SeqCst);
}

pub fn take_probe_request() -> bool {
    PROBE_ASKED.swap(false, Ordering::SeqCst)
}

// Only the parent app can request a reconnect through the worker pipe.
// A WeChat message or an MCP call cannot trigger this operation.
static RECONNECT_ASKED: AtomicBool = AtomicBool::new(false);

pub fn ask_reconnect() {
    RECONNECT_ASKED.store(true, Ordering::SeqCst);
}

/// The fixed text of a connection test. No user data.
pub const PROBE_TEXT: &str = "wx2gpt connection test from the Mac. Please answer with wx_reply for this request_id; any short text is fine. Nothing is sent to WeChat.";

/// A request taken by its reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Taken {
    /// The WeChat chat the request came from.
    Chat { context: String, generation: u64 },
    /// The Mac's connection test.
    Probe,
}

/// On disk: only the hashed ID, the owner tag and the expiry. The callback
/// URL may carry access, so it is kept with the secret in the Keychain.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Stored {
    version: u32,
    owner_tag: String,
    id: String,
    refresh_before: u64,
}

/// Keychain item for one subscription.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Sealed {
    url: String,
    secret: String,
}

#[derive(Clone)]
struct Live {
    id: String,
    dest: Destination,
    key: Vec<u8>,
    refresh_before: u64,
}

struct Request {
    id: String,
    text: String,
    context: String,
    created_ms: u64,
    last_notice_ms: u64,
    /// Subscription generation the request was sent under.
    generation: u64,
    /// Set only after the event got a 2xx answer.
    accepted: bool,
    /// The Mac's connection test, never answered into WeChat.
    probe: bool,
}

/// State and pending requests change together under one lock, so a
/// removal can never be undone by a request or a challenge in flight.
#[derive(Default)]
struct Inner {
    live: Option<Live>,
    generation: u64,
    pending: Vec<Request>,
}

/// Sends one signed webhook. Real network in production; fakes in tests.
type Transport =
    dyn Fn(&Destination, &[u8], &str, &str, u64, &[u8]) -> Result<Vec<u8>, SendError> + Send + Sync;

pub struct Service {
    dir: PathBuf,
    post: Box<Transport>,
    owner_tag: String,
    secrets: Arc<dyn Secrets + Send + Sync>,
    inner: Mutex<Inner>,
    /// Serializes subscribe, unsubscribe and forget end to end, including
    /// the network challenge and the save.
    lifecycle: Mutex<()>,
}

#[derive(Debug, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: &'static str,
    pub data: Option<Value>,
}

fn invalid(message: &'static str) -> RpcError {
    RpcError {
        code: INVALID_PARAMS,
        message,
        data: None,
    }
}

fn failed(reason: &'static str) -> RpcError {
    RpcError {
        code: SUBSCRIBE_FAILED,
        message: "subscription verification failed",
        data: Some(json!({ "reason": reason })),
    }
}

/// Deterministic ID scoped to owner, destination and event.
pub fn subscription_id(owner_tag: &str, url: &str, name: &str) -> String {
    let mut h = Sha256::new();
    for part in ["wx2gpt-dot-sub-v1", owner_tag, url, name] {
        h.update(part.as_bytes());
        h.update(b"\0");
    }
    format!("sub_{}", platform::hex(&h.finalize()[..16]))
}

fn now_secs() -> u64 {
    platform::now_ms() / 1000
}

/// Parses `{name, arguments, delivery, cursor}` strictly.
fn subscribe_params(
    params: &Value,
    with_secret: bool,
) -> Result<(Destination, Option<String>, Option<String>), RpcError> {
    let obj = params
        .as_object()
        .ok_or(invalid("params must be an object"))?;
    let allowed = ["name", "arguments", "delivery", "cursor"];
    if obj.keys().any(|k| !allowed.contains(&k.as_str())) {
        return Err(invalid("unexpected parameter"));
    }
    if obj.get("name").and_then(Value::as_str) != Some(EVENT_NAME) {
        return Err(invalid("unknown event"));
    }
    if !matches!(obj.get("cursor"), None | Some(Value::Null)) {
        return Err(invalid("replay is not supported; cursor must be null"));
    }
    let args = match obj.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err(invalid("arguments must be an object")),
    };
    if args.keys().any(|k| k != "activation_code") {
        return Err(invalid("unexpected argument"));
    }
    let code = match args.get("activation_code") {
        None => None,
        Some(Value::String(c)) if c.len() <= 32 => Some(c.clone()),
        Some(_) => return Err(invalid("activation_code must be a short string")),
    };
    let delivery = obj
        .get("delivery")
        .and_then(Value::as_object)
        .ok_or(invalid("delivery is required"))?;
    let mut keys: Vec<&str> = delivery.keys().map(String::as_str).collect();
    keys.sort_unstable();
    let expected: &[&str] = if with_secret {
        &["mode", "secret", "url"]
    } else {
        &["mode", "url"]
    };
    if keys != expected || delivery.get("mode").and_then(Value::as_str) != Some("webhook") {
        return Err(invalid("delivery must be a webhook"));
    }
    let dest = delivery
        .get("url")
        .and_then(Value::as_str)
        .and_then(webhook::parse_destination)
        .ok_or(invalid(
            "webhook url must be HTTPS on a trusted OpenAI host",
        ))?;
    let secret = if with_secret {
        let s = delivery
            .get("secret")
            .and_then(Value::as_str)
            .filter(|s| webhook::parse_secret(s).is_some())
            .ok_or(invalid("secret must be whsec_ + base64 of 24 to 64 bytes"))?;
        Some(s.to_owned())
    } else {
        None
    };
    Ok((dest, secret, code))
}

/// Reads and checks the Keychain item; any mismatch means "not connected".
fn unseal(secrets: &dyn Secrets, owner_tag: &str, stored: &Stored) -> Option<Live> {
    let raw = secrets.get(&stored.id).ok()?;
    let sealed: Sealed = serde_json::from_str(&raw).ok()?;
    let dest = webhook::parse_destination(&sealed.url)?;
    let key = webhook::parse_secret(&sealed.secret)?;
    platform::ct_eq(
        &subscription_id(owner_tag, &dest.url, EVENT_NAME),
        &stored.id,
    )
    .then_some(Live {
        id: stored.id.clone(),
        dest,
        key,
        refresh_before: stored.refresh_before,
    })
}

impl Service {
    /// Loads the stored subscription. Another owner's record, a missing or
    /// mismatching Keychain item, or an expired record are all purged.
    pub fn open(
        dir: &Path,
        owner_tag: &str,
        secrets: Arc<dyn Secrets + Send + Sync>,
    ) -> Result<Arc<Service>, &'static str> {
        Self::open_with(dir, owner_tag, secrets, Box::new(webhook::post))
    }

    fn open_with(
        dir: &Path,
        owner_tag: &str,
        secrets: Arc<dyn Secrets + Send + Sync>,
        post: Box<Transport>,
    ) -> Result<Arc<Service>, &'static str> {
        let stored = match private_fs::read_private_opt(&dir.join(STATE_NAME), MAX_STATE)? {
            None => None,
            Some(bytes) => serde_json::from_slice::<Stored>(&bytes).ok(),
        };
        let service = Arc::new(Service {
            dir: dir.to_owned(),
            owner_tag: owner_tag.to_owned(),
            secrets,
            post,
            inner: Mutex::new(Inner::default()),
            lifecycle: Mutex::new(()),
        });
        let live = stored
            .filter(|s| s.version == 2 && s.owner_tag == owner_tag && now_secs() < s.refresh_before)
            .and_then(|s| unseal(service.secrets.as_ref(), owner_tag, &s));
        match live {
            Some(live) => lock(&service.inner).live = Some(live),
            None => service.forget()?,
        }
        report(service.status(now_secs()));
        Ok(service)
    }

    fn status(&self, now: u64) -> DotStatus {
        match &lock(&self.inner).live {
            None => DotStatus::Waiting,
            Some(s) if now < s.refresh_before => DotStatus::Verified,
            Some(_) => DotStatus::Expired,
        }
    }

    /// Ends the current subscription in memory first, then on disk and in
    /// the Keychain. Pending requests die with it.
    fn drop_live(inner: &mut Inner) -> Option<String> {
        inner.generation += 1;
        Self::drop_pending(inner);
        inner.live.take().map(|l| l.id)
    }

    /// Pending requests die with their subscription; a test among them is
    /// reported as failed, so no "sent" state stays behind.
    fn drop_pending(inner: &mut Inner) {
        if inner.pending.iter().any(|r| r.probe) {
            report(DotStatus::ProbeFailed);
        }
        inner.pending.clear();
    }

    /// Removes the subscription and its secret. Used on disable and forget too.
    pub fn forget(&self) -> Result<(), &'static str> {
        let _op = lock(&self.lifecycle);
        let old = Self::drop_live(&mut lock(&self.inner));
        purge(&self.dir, self.secrets.as_ref(), old.as_deref())
    }

    /// Reset only the Dot conversation. Leave the tunnel, the WeChat
    /// worker and unrelated Codex requests running. If a verification is
    /// in progress, defer to the next sweep rather than wait on its HTTP call.
    pub fn reconnect_if_requested(&self) -> bool {
        if !RECONNECT_ASKED.load(Ordering::SeqCst) {
            return false;
        }
        let Ok(_op) = self.lifecycle.try_lock() else {
            return false;
        };
        if !RECONNECT_ASKED.swap(false, Ordering::SeqCst) {
            return false;
        }
        let current = lock(&self.inner).live.as_ref().map(|live| live.id.clone());
        if purge(&self.dir, self.secrets.as_ref(), current.as_deref()).is_err() {
            report(DotStatus::ReconnectFailed);
            return false;
        }
        Self::drop_live(&mut lock(&self.inner));
        *lock(&ACTIVATION) = None;
        PROBE_ASKED.store(false, Ordering::SeqCst);
        report(DotStatus::Waiting);
        true
    }

    fn save(&self, s: &Stored) -> Result<(), &'static str> {
        let bytes = serde_json::to_vec(s).map_err(|_| "encode failed")?;
        private_fs::write_private_atomic(&self.dir, STATE_NAME, &bytes)
    }

    /// events/subscribe: new (activation code), or refresh of the same ID.
    pub fn subscribe(&self, params: &Value) -> Result<Value, RpcError> {
        let (dest, secret, code) = subscribe_params(params, true)?;
        let secret = secret.ok_or(invalid("secret is required"))?;
        let key = webhook::parse_secret(&secret).ok_or(invalid("invalid secret"))?;
        let id = subscription_id(&self.owner_tag, &dest.url, EVENT_NAME);
        let _op = lock(&self.lifecycle);
        let now = now_secs();
        let (existing, lapsed) = match &lock(&self.inner).live {
            Some(l) if now < l.refresh_before => (Some(l.id.clone()), None),
            // An expired subscription needs a new activation code.
            Some(l) => (None, Some(l.id.clone())),
            None => (None, None),
        };
        match &existing {
            Some(current) if *current == id => {}
            Some(_) => {
                return Err(invalid(
                    "another subscription is active; turn Dot off and on again on the Mac to replace it",
                ))
            }
            None => {
                let ok = code.is_some_and(|c| take_activation(&c, platform::now_ms()));
                if !ok {
                    return Err(invalid(
                        "activation_code is missing, wrong, used or expired; show a new code in wx2gpt on the Mac",
                    ));
                }
            }
        }
        // Signed challenge before anything is stored or used. No user data.
        let challenge =
            platform::hex(&platform::random::<24>().map_err(|_| failed("challenge_failed"))?);
        let webhook_id = format!(
            "msg_{}",
            platform::hex(&platform::random::<16>().map_err(|_| failed("challenge_failed"))?)
        );
        let body = serde_json::to_vec(&json!({ "type": "verification", "challenge": challenge }))
            .map_err(|_| failed("challenge_failed"))?;
        match (self.post)(&dest, &key, &id, &webhook_id, now_secs(), &body) {
            Ok(resp) if webhook::challenge_echoed(&resp, &challenge) => {}
            Err(SendError::Timeout) => return Err(failed("timeout")),
            _ => return Err(failed("challenge_failed")),
        }
        let sealed = serde_json::to_string(&Sealed {
            url: dest.url.clone(),
            secret,
        })
        .map_err(|_| failed("challenge_failed"))?;
        self.secrets
            .set(&id, &sealed)
            .map_err(|_| failed("challenge_failed"))?;
        let refresh_before = now_secs() + REFRESH_SECS;
        let stored = Stored {
            version: 2,
            owner_tag: self.owner_tag.clone(),
            id: id.clone(),
            refresh_before,
        };
        if self.save(&stored).is_err() {
            if existing.is_none() {
                let _ = self.secrets.delete(&id);
            }
            return Err(failed("challenge_failed"));
        }
        if let Some(old) = lapsed.filter(|old| *old != id) {
            let _ = self.secrets.delete(&old);
        }
        {
            let mut inner = lock(&self.inner);
            if existing.is_none() {
                inner.generation += 1;
                Self::drop_pending(&mut inner);
            }
            inner.live = Some(Live {
                id: id.clone(),
                dest,
                key,
                refresh_before,
            });
        }
        report(DotStatus::Verified);
        Ok(json!({
            "id": id,
            "refreshBefore": webhook::rfc3339(refresh_before),
            "cursor": null,
            "truncated": false
        }))
    }

    /// events/unsubscribe: removes only the matching subscription. Idempotent.
    pub fn unsubscribe(&self, params: &Value) -> Result<Value, RpcError> {
        let (dest, _, _) = subscribe_params(params, false)?;
        let id = subscription_id(&self.owner_tag, &dest.url, EVENT_NAME);
        let _op = lock(&self.lifecycle);
        let old = {
            let mut inner = lock(&self.inner);
            if inner.live.as_ref().is_some_and(|l| l.id == id) {
                Self::drop_live(&mut inner)
            } else {
                None
            }
        };
        if let Some(old) = old {
            report(DotStatus::Waiting);
            purge(&self.dir, self.secrets.as_ref(), Some(&old))
                .map_err(|_| invalid("could not remove the subscription"))?;
        }
        Ok(json!({}))
    }

    /// Sends one `/dot` request as a signed event. Never retried. The
    /// request becomes answerable only after a 2xx answer, and only while
    /// the same subscription is still live.
    pub fn submit(&self, text: &str, context: &str) -> Result<(), SubmitError> {
        self.send_request(text, context, false)
    }

    /// The Mac's connection test: one fixed request through the same
    /// signed event path. A correlated reply reports `probe-ok`; nothing
    /// reaches WeChat.
    pub fn probe(&self) {
        if self.send_request(PROBE_TEXT, "", true).is_err() {
            report(DotStatus::ProbeFailed);
        }
    }

    fn send_request(&self, text: &str, context: &str, probe: bool) -> Result<(), SubmitError> {
        let random = || platform::random::<16>().map_err(|_| SubmitError::Local);
        let request_id = format!("req_{}", platform::hex(&random()?));
        let event_id = format!("evt_{}", platform::hex(&random()?));
        let now = now_secs();
        let (live, generation) = {
            let mut inner = lock(&self.inner);
            let live = match &inner.live {
                Some(l) if now < l.refresh_before => l.clone(),
                _ => return Err(SubmitError::NotConnected),
            };
            let now_ms = platform::now_ms();
            // Only expire() removes timed-out requests, so it can notify
            // the original chat or end a pending connection test.
            if probe && inner.pending.iter().any(|r| r.probe) {
                return Ok(());
            }
            if inner.pending.len() >= MAX_PENDING {
                return Err(SubmitError::TooMany);
            }
            let generation = inner.generation;
            inner.pending.push(Request {
                id: request_id.clone(),
                text: text.to_owned(),
                context: context.to_owned(),
                created_ms: now_ms,
                last_notice_ms: now_ms,
                generation,
                accepted: false,
                probe,
            });
            (live, generation)
        };
        let body = serde_json::to_vec(&json!({
            "eventId": event_id,
            "name": EVENT_NAME,
            "timestamp": webhook::rfc3339(now),
            "data": { "request_id": request_id, "text": text },
            "cursor": null
        }))
        .map_err(|_| SubmitError::Local)?;
        let sent = (self.post)(&live.dest, &live.key, &live.id, &event_id, now, &body).is_ok();
        let mut inner = lock(&self.inner);
        let current = inner.generation == generation;
        let pos = inner.pending.iter().position(|r| r.id == request_id);
        match (sent, current, pos) {
            (true, true, Some(i)) => {
                inner.pending[i].accepted = true;
                // Publish acceptance before a fast reply can take the request.
                report(if probe {
                    DotStatus::ProbeSent
                } else {
                    DotStatus::Accepted
                });
                Ok(())
            }
            (_, _, pos) => {
                if let Some(i) = pos {
                    inner.pending.remove(i);
                }
                Err(if sent {
                    SubmitError::NotConnected
                } else {
                    SubmitError::NotAccepted
                })
            }
        }
    }

    /// The request, if it belongs to the live, unexpired subscription and
    /// Dot accepted it.
    fn usable(inner: &Inner, id: &str, now_ms: u64) -> Option<usize> {
        let live = inner.live.as_ref()?;
        if now_ms / 1000 >= live.refresh_before {
            return None;
        }
        inner.pending.iter().position(|r| {
            r.id == id && r.accepted && r.generation == inner.generation && !expired(r, now_ms)
        })
    }

    /// Scoped fetch of one delivered request by its ID.
    pub fn fetch(&self, id: &str) -> Option<String> {
        let inner = lock(&self.inner);
        let i = Self::usable(&inner, id, platform::now_ms())?;
        Some(inner.pending[i].text.clone())
    }

    /// Consumes a request once: its WeChat context, or the probe.
    pub fn take(&self, id: &str) -> Option<Taken> {
        let mut inner = lock(&self.inner);
        let i = Self::usable(&inner, id, platform::now_ms())?;
        let r = inner.pending.remove(i);
        // Publish the result while it still belongs to this subscription.
        Some(if r.probe {
            report(DotStatus::ProbeOk);
            Taken::Probe
        } else {
            report(DotStatus::CloudReplied);
            Taken::Chat {
                context: r.context,
                generation: r.generation,
            }
        })
    }

    /// True while a verified, unexpired subscription exists.
    pub fn connected(&self) -> bool {
        self.status(now_secs()) == DotStatus::Verified
    }

    /// A slow WeChat confirmation for an earlier subscription cannot
    /// establish that a new conversation is working.
    fn mark_replied(&self, generation: u64) {
        let inner = lock(&self.inner);
        if inner.generation == generation
            && inner
                .live
                .as_ref()
                .is_some_and(|live| live.refresh_before > now_secs())
        {
            report(DotStatus::Replied);
        }
    }

    /// Pending events have a transport acknowledgement, not evidence of
    /// active work. Never send a waiting message for a Mac-only probe.
    pub(crate) fn waiting(&self, now: u64, interval: Duration) -> Vec<(String, u64)> {
        let mut inner = lock(&self.inner);
        if inner
            .live
            .as_ref()
            .is_none_or(|l| now / 1000 >= l.refresh_before)
        {
            return Vec::new();
        }
        let generation = inner.generation;
        let mut reports = Vec::new();
        for r in &mut inner.pending {
            if r.probe || !r.accepted || r.generation != generation || expired(r, now) {
                continue;
            }
            if Duration::from_millis(now.saturating_sub(r.last_notice_ms)) >= interval {
                r.last_notice_ms = now;
                reports.push((r.context.clone(), (now - r.created_ms) / 60_000));
            }
        }
        reports
    }

    /// Expired requests, plus every accepted request once the subscription
    /// itself expired. Returns the contexts to notify.
    pub fn expire(&self) -> Vec<String> {
        let now = platform::now_ms();
        let mut inner = lock(&self.inner);
        let lapsed = inner
            .live
            .as_ref()
            .is_some_and(|l| now / 1000 >= l.refresh_before);
        let mut probe_lapsed = false;
        let gone: Vec<String> = inner
            .pending
            .extract_if(.., |r| lapsed || expired(r, now))
            .filter(|r| {
                probe_lapsed |= r.probe;
                r.accepted && !r.probe
            })
            .map(|r| r.context)
            .collect();
        if probe_lapsed {
            report(DotStatus::ProbeFailed);
        }
        if lapsed && inner.live.as_ref().is_some_and(|l| l.refresh_before > 0) {
            // Report once, then keep the record until a refresh or removal.
            if let Some(l) = inner.live.as_mut() {
                l.refresh_before = 0;
            }
            report(DotStatus::Expired);
        }
        gone
    }
}

fn expired(r: &Request, now_ms: u64) -> bool {
    now_ms
        .checked_sub(r.created_ms)
        .is_none_or(|age| age >= TTL_MS)
}

/// Deletes the stored subscription file and its Keychain item.
pub fn purge(dir: &Path, secrets: &dyn Secrets, id: Option<&str>) -> Result<(), &'static str> {
    let path = dir.join(STATE_NAME);
    let on_disk = private_fs::read_private_opt(&path, MAX_STATE)
        .ok()
        .flatten()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.get("id").and_then(Value::as_str).map(str::to_owned));
    for id in [id.map(str::to_owned), on_disk].into_iter().flatten() {
        secrets.delete(&id)?;
    }
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err("could not remove the Dot subscription"),
    }
}

fn rpc(result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(v) => json!({ "ok": true, "result": v }),
        Err(e) => json!({ "ok": false, "code": e.code, "message": e.message, "data": e.data }),
    }
}

/// Worker side of the event socket. One JSON object per line.
pub fn handle(service: &Service, sink: &dyn Sink, line: &[u8]) -> Value {
    let Ok(Value::Object(req)) = serde_json::from_slice::<Value>(line) else {
        return rpc(Err(invalid("bad request")));
    };
    if req.keys().any(|k| k != "op" && k != "params") {
        return rpc(Err(invalid("bad request")));
    }
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let only = |keys: &[&str]| {
        params
            .as_object()
            .is_some_and(|p| p.len() == keys.len() && keys.iter().all(|k| p.contains_key(*k)))
    };
    match req.get("op").and_then(Value::as_str) {
        Some("subscribe") => rpc(service.subscribe(&params)),
        Some("unsubscribe") => rpc(service.unsubscribe(&params)),
        Some("fetch" | "reply")
            if !only(if req["op"] == "fetch" {
                &["request_id"]
            } else {
                &["request_id", "text"]
            }) =>
        {
            rpc(Err(invalid("unexpected or missing arguments")))
        }
        Some("fetch") => {
            let id = params
                .get("request_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            match service.fetch(id) {
                Some(text) => rpc(Ok(json!({ "request_id": id, "text": text }))),
                None => rpc(Err(invalid("unknown, expired or answered request"))),
            }
        }
        Some("reply") => {
            let (Some(id), Some(text)) = (
                params.get("request_id").and_then(Value::as_str),
                params.get("text").and_then(Value::as_str),
            ) else {
                return rpc(Err(invalid("request_id and text are required")));
            };
            if text.trim().is_empty() || text.len() > MAX_TEXT {
                return rpc(Err(invalid(
                    "text must be non-empty and at most 4000 bytes",
                )));
            }
            match service.take(id) {
                Some(Taken::Probe) => rpc(Ok(json!({ "delivery": "test" }))),
                Some(Taken::Chat {
                    context,
                    generation,
                }) => {
                    let delivery = sink.deliver(&context, text);
                    if delivery == crate::wechat::Delivery::Confirmed {
                        service.mark_replied(generation);
                    }
                    rpc(Ok(json!({ "delivery": delivery.label() })))
                }
                None => rpc(Err(invalid("unknown, expired or already answered request"))),
            }
        }
        _ => rpc(Err(invalid("unknown operation"))),
    }
}

struct ConnSlot(Arc<AtomicUsize>);

impl Drop for ConnSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Removes the socket file when the worker stops.
pub struct SocketGuard(PathBuf);

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Serves the owner-only event socket in the private desktop directory.
pub fn serve(
    dir: &Path,
    service: Arc<Service>,
    sink: Arc<dyn Sink>,
) -> Result<SocketGuard, String> {
    private_fs::check_private_dir(dir).map_err(str::to_owned)?;
    let path = dir.join(SOCKET_NAME);
    match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_socket() && m.uid() == private_fs::uid() => {
            fs::remove_file(&path).map_err(|_| "could not remove stale Dot socket".to_owned())?;
        }
        Ok(_) => return Err("unexpected file at the Dot socket path".into()),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => return Err("Dot socket path unavailable".into()),
    }
    let listener =
        UnixListener::bind(&path).map_err(|_| "could not create the Dot socket".to_owned())?;
    let guard = SocketGuard(path.clone());
    fs::set_permissions(&path, Permissions::from_mode(0o600))
        .map_err(|_| "could not restrict the Dot socket".to_owned())?;
    let uid = private_fs::uid();
    let active = Arc::new(AtomicUsize::new(0));
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if private_fs::peer_uid(&stream) != Some(uid) {
                continue;
            }
            let admitted = active
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                    (n < MAX_SOCKET_CONNS).then_some(n + 1)
                })
                .is_ok();
            if !admitted {
                let _ =
                    (&stream).write_all(b"{\"ok\":false,\"code\":-32000,\"message\":\"busy\"}\n");
                continue;
            }
            let slot = ConnSlot(active.clone());
            let service = service.clone();
            let sink = sink.clone();
            thread::spawn(move || {
                let _slot = slot;
                let _ = stream.set_read_timeout(Some(SOCKET_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SOCKET_TIMEOUT));
                let Some(line) = read_bounded_line(&mut BufReader::new(&stream), MAX_SOCKET_LINE)
                else {
                    return;
                };
                let resp = handle(&service, sink.as_ref(), &line);
                let mut out = serde_json::to_vec(&resp).unwrap_or_default();
                out.push(b'\n');
                let _ = (&stream).write_all(&out);
            });
        }
    });
    Ok(guard)
}

#[cfg(test)]
mod tests;
