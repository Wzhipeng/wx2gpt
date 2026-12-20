use crate::wechat;

const KEYCHAIN_SERVICE: &str = "org.wx2gpt.desktop.ilink";
const DOT_KEYCHAIN_SERVICE: &str = "org.wx2gpt.desktop.dot";

/// Secret storage for bot tokens, keyed by normalized bot id.
pub trait Secrets {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str>;
    fn get(&self, account: &str) -> Result<String, &'static str>;
    /// Succeeds if the item is gone afterwards (including "never existed").
    fn delete(&self, account: &str) -> Result<(), &'static str>;
}

/// macOS Keychain generic passwords. No plaintext fallback exists.
#[cfg(target_os = "macos")]
pub struct Keychain;

#[cfg(target_os = "macos")]
impl Secrets for Keychain {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str> {
        security_framework::passwords::set_generic_password(
            KEYCHAIN_SERVICE,
            account,
            secret.as_bytes(),
        )
        .map_err(|_| "Keychain write failed")
    }

    fn get(&self, account: &str) -> Result<String, &'static str> {
        let bytes = security_framework::passwords::get_generic_password(KEYCHAIN_SERVICE, account)
            .map_err(|_| "bot token not found in Keychain")?;
        String::from_utf8(bytes)
            .ok()
            .filter(|t| wechat::token_ok(t))
            .ok_or("bot token in Keychain is invalid")
    }

    fn delete(&self, account: &str) -> Result<(), &'static str> {
        const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
        match security_framework::passwords::delete_generic_password(KEYCHAIN_SERVICE, account) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(_) => Err("Keychain delete failed"),
        }
    }
}

/// Webhook secrets for the Dot event subscription, keyed by subscription ID.
#[cfg(target_os = "macos")]
pub struct DotKeychain;

#[cfg(target_os = "macos")]
impl Secrets for DotKeychain {
    fn set(&self, account: &str, secret: &str) -> Result<(), &'static str> {
        security_framework::passwords::set_generic_password(
            DOT_KEYCHAIN_SERVICE,
            account,
            secret.as_bytes(),
        )
        .map_err(|_| "Keychain write failed")
    }

    fn get(&self, account: &str) -> Result<String, &'static str> {
        let bytes =
            security_framework::passwords::get_generic_password(DOT_KEYCHAIN_SERVICE, account)
                .map_err(|_| "Dot secret not found in Keychain")?;
        String::from_utf8(bytes).map_err(|_| "Dot secret in Keychain is invalid")
    }

    fn delete(&self, account: &str) -> Result<(), &'static str> {
        const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
        match security_framework::passwords::delete_generic_password(DOT_KEYCHAIN_SERVICE, account)
        {
            Ok(()) => Ok(()),
            Err(e) if e.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
            Err(_) => Err("Keychain delete failed"),
        }
    }
}
