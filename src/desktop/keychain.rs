use crate::wechat;

const KEYCHAIN_SERVICE: &str = "org.wx2gpt.desktop.ilink";
const DOT_KEYCHAIN_SERVICE: &str = "org.wx2gpt.desktop.dot";
const TUNNEL_KEYCHAIN_SERVICE: &str = "org.wx2gpt.desktop.tunnel";

/// Secret storage for bot tokens, keyed by normalized bot id.
pub trait Secrets {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str>;
    fn get(&self, account: &str) -> Result<String, &'static str>;
    /// Succeeds if the item is gone afterwards (including "never existed").
    fn delete(&self, account: &str) -> Result<(), &'static str>;
}

#[cfg(target_os = "macos")]
fn write(service: &str, account: &str, secret: &str) -> Result<(), &'static str> {
    security_framework::passwords::set_generic_password(service, account, secret.as_bytes())
        .map_err(|_| "Keychain write failed")
}

#[cfg(target_os = "macos")]
fn read(service: &str, account: &str) -> Option<Vec<u8>> {
    security_framework::passwords::get_generic_password(service, account).ok()
}

#[cfg(target_os = "macos")]
fn remove(service: &str, account: &str) -> Result<(), &'static str> {
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    match security_framework::passwords::delete_generic_password(service, account) {
        Ok(()) => Ok(()),
        Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
        Err(_) => Err("Keychain delete failed"),
    }
}

/// macOS Keychain generic passwords. No plaintext fallback exists.
#[cfg(target_os = "macos")]
pub struct Keychain;

#[cfg(target_os = "macos")]
impl Secrets for Keychain {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str> {
        write(KEYCHAIN_SERVICE, account, secret)
    }

    fn get(&self, account: &str) -> Result<String, &'static str> {
        let bytes = read(KEYCHAIN_SERVICE, account).ok_or("bot token not found in Keychain")?;
        String::from_utf8(bytes)
            .ok()
            .filter(|t| wechat::token_ok(t))
            .ok_or("bot token in Keychain is invalid")
    }

    fn delete(&self, account: &str) -> Result<(), &'static str> {
        remove(KEYCHAIN_SERVICE, account)
    }
}

/// Webhook secrets for the Dot event subscription, keyed by subscription ID.
#[cfg(target_os = "macos")]
pub struct DotKeychain;

#[cfg(target_os = "macos")]
impl Secrets for DotKeychain {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str> {
        write(DOT_KEYCHAIN_SERVICE, account, secret)
    }

    fn get(&self, account: &str) -> Result<String, &'static str> {
        let bytes =
            read(DOT_KEYCHAIN_SERVICE, account).ok_or("Dot secret not found in Keychain")?;
        String::from_utf8(bytes).map_err(|_| "Dot secret in Keychain is invalid")
    }

    fn delete(&self, account: &str) -> Result<(), &'static str> {
        remove(DOT_KEYCHAIN_SERVICE, account)
    }
}

/// The runtime key for Dot's tunnel, saved only with the user's consent.
/// One item per paired bot, so another pairing never sees it.
#[cfg(target_os = "macos")]
pub struct TunnelKeychain;

#[cfg(target_os = "macos")]
impl Secrets for TunnelKeychain {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str> {
        write(TUNNEL_KEYCHAIN_SERVICE, account, secret)
    }

    fn get(&self, account: &str) -> Result<String, &'static str> {
        let bytes = read(TUNNEL_KEYCHAIN_SERVICE, account)
            .ok_or("Dot connection key not found in Keychain")?;
        String::from_utf8(bytes).map_err(|_| "Dot connection key in Keychain is invalid")
    }

    fn delete(&self, account: &str) -> Result<(), &'static str> {
        remove(TUNNEL_KEYCHAIN_SERVICE, account)
    }
}
