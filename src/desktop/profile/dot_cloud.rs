//! How this Mac reaches Dot's cloud side. Set up on the Dot page, cleared
//! whenever Dot is turned off or the pairing ends. Holds no secret: a
//! runtime key is only ever in memory or the Keychain.

use serde::{Deserialize, Serialize};

use super::is_false;
use crate::desktop::tunnel::input::TunnelId;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DotCloud {
    /// The Tunnel the bundled helper connects. None: the user runs their
    /// own tunnel (the advanced path for earlier setups).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel: Option<String>,
    /// The runtime key is kept in the Keychain; otherwise only until
    /// wx2gpt quits.
    #[serde(default, skip_serializing_if = "is_false")]
    pub key_saved: bool,
    /// The user confirmed the wx2gpt plugin is added in ChatGPT and turned
    /// on. wx2gpt cannot see this itself.
    #[serde(default, skip_serializing_if = "is_false")]
    pub plugin_ready: bool,
}

impl DotCloud {
    pub fn valid(&self) -> bool {
        self.tunnel
            .as_deref()
            .is_none_or(|t| TunnelId::parse(t).is_ok_and(|id| id.as_str() == t))
            && !(self.key_saved && self.tunnel.is_none())
    }

    /// The bundled helper's tunnel, if this setup uses it.
    pub fn helper_tunnel(&self) -> Option<TunnelId> {
        self.tunnel.as_deref().and_then(|t| TunnelId::parse(t).ok())
    }
}
