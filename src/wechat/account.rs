use super::http::{nonempty, str_at, BASE};
use crate::platform::private_fs;
use reqwest::header::HeaderValue;
use serde_json::Value;
use std::path::Path;

const MAX_ACCOUNT_FILE: u64 = 1 << 20;

/// A binding exposes its token to the transport only as a sensitive header.
pub struct Account {
    pub bot: String,
    pub owner: String,
    token: String,
    pub initial_cursor: String,
    /// Validated origin for API calls; the fixed host unless pairing named
    /// another trusted one.
    base: String,
}

impl Account {
    /// Use a separate, domain-specific key for local state. No caller needs the bearer token.
    pub(crate) fn local_key(&self, revision: u64) -> ring::aead::LessSafeKey {
        use ring::{aead, hkdf};
        let salt = hkdf::Salt::new(hkdf::HKDF_SHA256, b"wx2gpt local state v1");
        let secret = salt.extract(self.token.as_bytes());
        let purpose = [
            self.bot.as_bytes(),
            b"\0",
            self.owner.as_bytes(),
            b"\0",
            self.base.as_bytes(),
            &revision.to_le_bytes(),
        ];
        let key = secret
            .expand(&purpose, &aead::AES_256_GCM)
            .expect("fixed key length");
        aead::LessSafeKey::new(key.into())
    }

    /// Transfer an explicitly selected local account directly to Keychain pairing.
    #[cfg(target_os = "macos")]
    pub(crate) fn into_pairing(self) -> super::pairing::Confirmed {
        super::pairing::Confirmed {
            bot: self.bot,
            owner: self.owner,
            token: self.token,
            base: self.base,
        }
    }

    pub(super) fn authorization(&self) -> Result<HeaderValue, reqwest::header::InvalidHeaderValue> {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", self.token))?;
        value.set_sensitive(true);
        Ok(value)
    }

    /// A binding from another source (desktop Keychain). An empty cursor is
    /// valid for a freshly paired bot.
    pub fn new(
        bot: String,
        owner: String,
        token: String,
        initial_cursor: String,
    ) -> Result<Account, &'static str> {
        if !binding_ok(&bot, &owner) || !token_ok(&token) {
            return Err("invalid binding");
        }
        Ok(Account {
            bot,
            owner,
            token,
            initial_cursor,
            base: BASE.to_owned(),
        })
    }

    /// The same binding talking to `base`, which must be a trusted origin;
    /// anything else fails closed instead of falling back.
    pub fn with_base(mut self, base: &str) -> Result<Account, &'static str> {
        self.base = super::hosts::normalized_origin(base).ok_or("unexpected WeChat server")?;
        Ok(self)
    }

    /// The origin API calls go to.
    pub fn api_base(&self) -> &str {
        &self.base
    }
}

pub fn binding_ok(bot: &str, owner: &str) -> bool {
    safe_id(bot) && owner_ok(owner)
}

pub(super) fn owner_ok(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.bytes().all(|b| b.is_ascii_graphic())
}

/// Bot tokens are opaque printable ASCII without whitespace.
pub fn token_ok(token: &str) -> bool {
    !token.is_empty() && token.len() <= 4096 && token.bytes().all(|b| b.is_ascii_graphic())
}

/// `xxx@im.bot` and `xxx-im-bot` name the same bot; locks and state use the latter.
pub fn normalize_bot_id(id: &str) -> Option<String> {
    let id = match id.strip_suffix("@im.bot") {
        Some(prefix) => format!("{prefix}-im-bot"),
        None => id.to_owned(),
    };
    safe_id(&id).then_some(id)
}

/// Loads the single OpenClaw account read-only.
pub fn load_account() -> Result<Account, &'static str> {
    let mut dir = private_fs::home_dir()?;
    for part in [".openclaw", "openclaw-weixin"] {
        dir.push(part);
        private_fs::check_private_dir(&dir)
            .map_err(|_| "OpenClaw weixin directory must be private (0700)")?;
    }
    let ids = read_json(&dir.join("accounts.json"))?;
    let bot = match ids.as_array().map(Vec::as_slice) {
        Some([Value::String(id)]) if safe_id(id) => id.clone(),
        _ => return Err("accounts.json must hold exactly one safe account id"),
    };
    let accounts = dir.join("accounts");
    private_fs::check_private_dir(&accounts)
        .map_err(|_| "OpenClaw accounts directory must be private (0700)")?;
    let config = read_json(&accounts.join(format!("{bot}.json")))?;
    let sync = read_json(&accounts.join(format!("{bot}.sync.json")))?;
    let token = nonempty(&config, "token").ok_or("account token missing")?;
    let owner = nonempty(&config, "userId").ok_or("account owner missing")?;
    if !base_ok(str_at(&config, "baseUrl").unwrap_or("")) {
        return Err("unexpected account baseUrl");
    }
    let initial_cursor = nonempty(&sync, "get_updates_buf").ok_or("invalid sync cursor")?;
    Account::new(bot, owner, token, initial_cursor)
}

fn read_json(path: &Path) -> Result<Value, &'static str> {
    let bytes = private_fs::read_private(path, MAX_ACCOUNT_FILE)
        .map_err(|_| "OpenClaw account files must be private (0600) regular files")?;
    serde_json::from_slice(&bytes).map_err(|_| "account file is not valid JSON")
}

pub fn safe_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn base_ok(url: &str) -> bool {
    url == BASE || url.strip_suffix('/') == Some(BASE)
}
