//! What the user pastes: a Tunnel ID and a runtime key. Both are checked
//! strictly before anything is saved or started.

/// A tunnel id in the exact form the official client accepts:
/// `tunnel_` + 32 lowercase letters or digits, optionally after a 4
/// character namespace (`tunnel_abcd_…`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelId(String);

fn lower_alnum(s: &str, len: usize) -> bool {
    s.len() == len
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

impl TunnelId {
    pub fn parse(text: &str) -> Result<TunnelId, &'static str> {
        let id = text.trim();
        let rest = id
            .strip_prefix("tunnel_")
            .ok_or("A Tunnel ID starts with tunnel_. Copy it from the Tunnels page.")?;
        let ok = match rest.split_once('_') {
            None => lower_alnum(rest, 32),
            Some((space, tail)) => lower_alnum(space, 4) && lower_alnum(tail, 32),
        };
        if ok {
            Ok(TunnelId(id.to_owned()))
        } else {
            Err("This is not a complete Tunnel ID. Copy it again from the Tunnels page.")
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A runtime API key. Never printed: no `Display`, and `Debug` hides it.
/// Admin keys are refused: the tunnel only needs a restricted runtime key.
#[derive(Clone, PartialEq, Eq)]
pub struct RuntimeKey(String);

impl std::fmt::Debug for RuntimeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RuntimeKey(hidden)")
    }
}

const KEY_LEN: std::ops::RangeInclusive<usize> = 20..=512;

/// Why a pasted key cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProblem {
    /// An admin key: never needed, never accepted.
    Admin,
    /// Not a whole API key.
    Incomplete,
}

impl RuntimeKey {
    pub fn parse(text: &str) -> Result<RuntimeKey, KeyProblem> {
        let key = text.trim();
        if key.starts_with("sk-admin-") {
            return Err(KeyProblem::Admin);
        }
        let body = key.strip_prefix("sk-").ok_or(KeyProblem::Incomplete)?;
        let chars = body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if !KEY_LEN.contains(&key.len()) || !chars {
            return Err(KeyProblem::Incomplete);
        }
        Ok(RuntimeKey(key.to_owned()))
    }

    /// The key itself, only for the Keychain and the helper's private pipe.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alnum(n: usize) -> String {
        "0123456789abcdefghijklmnopqrstuvwxyz"
            .chars()
            .cycle()
            .take(n)
            .collect()
    }

    #[test]
    fn tunnel_ids_match_the_official_form() {
        let plain = format!("tunnel_{}", alnum(32));
        assert_eq!(
            TunnelId::parse(&format!("  {plain}\n")).unwrap().as_str(),
            plain
        );
        let spaced = format!("tunnel_ab12_{}", alnum(32));
        assert!(TunnelId::parse(&spaced).is_ok());
        for bad in [
            String::new(),
            alnum(32),
            format!("tunnel_{}", alnum(31)),
            format!("tunnel_{}", alnum(33)),
            format!("tunnel_{}", alnum(32).to_uppercase()),
            format!("tunnel_abc_{}", alnum(32)),
            format!("tunnel_ab12_{}_x", alnum(32)),
            format!("tunnel_{} --x", alnum(32)),
            format!("tunnel_{}\u{200b}", &alnum(32)),
        ] {
            assert!(TunnelId::parse(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn runtime_keys_are_checked_and_never_printed() {
        // Built from fragments: no key-like literal in the source.
        let key = ["sk", "-", "proj", "-", &alnum(40)].concat();
        let parsed = RuntimeKey::parse(&format!("{key}\n")).unwrap();
        assert_eq!(parsed.expose(), key);
        assert_eq!(format!("{parsed:?}"), "RuntimeKey(hidden)");
        let admin = ["sk", "-", "admin", "-", &alnum(40)].concat();
        assert_eq!(RuntimeKey::parse(&admin), Err(KeyProblem::Admin));
        for bad in [
            String::new(),
            alnum(40),
            ["sk", "-", "short"].concat(),
            ["sk", "-", &alnum(20), " ", &alnum(20)].concat(),
            ["sk", "-", &alnum(20), "\"", &alnum(20)].concat(),
            ["sk", "-", &alnum(600)].concat(),
        ] {
            assert_eq!(
                RuntimeKey::parse(&bad),
                Err(KeyProblem::Incomplete),
                "{bad:?}"
            );
        }
    }
}
