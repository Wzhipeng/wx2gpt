//! Dot on this Mac: the guided setup's state, kept in step on every tick.
//!
//! The connection helper runs only while Dot is on, WeChat is connected,
//! cloud access uses the bundled helper and a key is at hand (typed this
//! session or saved in the Keychain with consent). Stopping, turning Dot
//! off, unpairing and quitting end it and forget any shown code and copied
//! instructions.

mod actions;
mod clipboard;

use std::time::{Duration, Instant};

use super::Controller;
use crate::desktop::dot_setup::{CloudLink, Facts, Problem};
use crate::desktop::tunnel::{Cloud, Connector, Halt, Phase, RuntimeKey, Wanted};
use crate::desktop::worker::{DotState, Probe};
use crate::desktop::{Profile, Secrets, TunnelKeychain};
pub(super) use actions::{KEYS_PAGE, PLUGINS_PAGE, TUNNELS_PAGE};

use clipboard::Transient;

/// How long shown instructions keep their code.
const CODE_LIFE: Duration = Duration::from_secs(10 * 60);

/// Whose key it is: the pairing and the tunnel it was entered for. A key
/// is only ever used for exactly these.
#[derive(Debug, Clone, PartialEq, Eq)]
struct KeyFor {
    bot: String,
    owner: String,
    tunnel: String,
}

fn key_context(meta: &Profile) -> Option<KeyFor> {
    let binding = meta.binding.as_ref()?;
    let tunnel = meta.dot_cloud.as_ref()?.helper_tunnel()?;
    Some(KeyFor {
        bot: binding.bot.clone(),
        owner: binding.owner.clone(),
        tunnel: tunnel.as_str().to_owned(),
    })
}

/// Which setup pages were opened this session, so the main action moves
/// on to the next one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::desktop::macos) struct Opened {
    pub tunnels: bool,
    pub keys: bool,
    pub plugins: bool,
}

pub(super) struct DotFlow {
    connector: Connector,
    /// The runtime key and what it is for: typed this session, or read
    /// once from the Keychain.
    key: Option<(KeyFor, RuntimeKey)>,
    /// The Keychain was already asked for this context's key.
    looked_up: Option<KeyFor>,
    pub(super) opened: Opened,
    /// The one automatic connection test after a subscription is verified.
    auto_tested: bool,
    /// When the code in the shown instructions stops working.
    code_until: Option<Instant>,
    clip: Transient,
}

impl DotFlow {
    pub(super) fn new() -> DotFlow {
        DotFlow {
            connector: Connector::new(),
            key: None,
            looked_up: None,
            opened: Opened::default(),
            auto_tested: false,
            code_until: None,
            clip: Transient::default(),
        }
    }

    /// Instructions with a fresh code were just shown.
    pub(super) fn code_shown(&mut self) {
        self.code_until = Some(Instant::now() + CODE_LIFE);
    }

    /// Minutes the shown code still works, if any.
    pub(super) fn code_minutes_left(&self) -> Option<u64> {
        let left = self.code_until?.checked_duration_since(Instant::now())?;
        Some(left.as_secs().div_ceil(60).max(1))
    }
}

fn problem(halt: Halt) -> Problem {
    match halt {
        Halt::NoHelper => Problem::NoHelper,
        Halt::Changed => Problem::Changed,
        Halt::AppLocation => Problem::AppLocation,
        Halt::KeptStopping => Problem::KeptStopping,
        Halt::Refused(cloud) => refusal(cloud).unwrap_or(Problem::Unreachable),
    }
}

fn refusal(cloud: Cloud) -> Option<Problem> {
    match cloud {
        Cloud::KeyRejected => Some(Problem::KeyRejected),
        Cloud::NoPermission => Some(Problem::NoPermission),
        Cloud::TunnelNotFound => Some(Problem::TunnelNotFound),
        Cloud::Unreachable => Some(Problem::Unreachable),
        Cloud::Starting | Cloud::Connected => None,
    }
}

impl Controller {
    /// How Dot reaches the cloud, from settings and the helper's report.
    fn cloud_link(&self, meta: &Profile) -> CloudLink {
        let Some(cloud) = &meta.dot_cloud else {
            return CloudLink::NotSet;
        };
        if cloud.helper_tunnel().is_none() {
            return CloudLink::Own;
        }
        if self.dot_key(meta).is_none() {
            return CloudLink::NeedsKey;
        }
        match self.core().dot.connector.phase() {
            Phase::Running(Cloud::Connected) => CloudLink::Connected,
            Phase::Running(cloud) => {
                refusal(cloud).map_or(CloudLink::Connecting, CloudLink::Problem)
            }
            Phase::Halted(halt) => CloudLink::Problem(problem(halt)),
            Phase::Idle | Phase::Starting | Phase::Restarting => CloudLink::Connecting,
        }
    }

    pub(super) fn dot_facts(&self, meta: &Profile) -> Facts {
        let running = self.worker_running();
        let report = self
            .core()
            .worker
            .as_ref()
            .map(|w| w.dot())
            .unwrap_or_default();
        Facts {
            paired: meta.binding.is_some(),
            dot_on: meta.dot_events,
            wechat: running,
            cloud: self.cloud_link(meta),
            plugin_ready: meta.dot_cloud.as_ref().is_some_and(|c| c.plugin_ready),
            subscription: report.state,
            code_pending: report.state != DotState::Verified
                && self.core().dot.code_minutes_left().is_some(),
            probe: report.probe,
            agent_replied: report.cloud_replied,
            wechat_replied: report.replied,
        }
    }

    /// The key for this pairing and tunnel: in memory, or read once from
    /// the Keychain when the user chose to save it. A key kept for another
    /// pairing or tunnel is dropped, never used.
    fn dot_key(&self, meta: &Profile) -> Option<RuntimeKey> {
        let Some(context) = key_context(meta) else {
            self.core_mut().dot.key = None;
            return None;
        };
        {
            let mut core = self.core_mut();
            match &core.dot.key {
                Some((made_for, key)) if *made_for == context => return Some(key.clone()),
                Some(_) => core.dot.key = None,
                None => {}
            }
        }
        let saved = meta.dot_cloud.as_ref().is_some_and(|c| c.key_saved);
        if !saved || self.core().dot.looked_up.as_ref() == Some(&context) {
            return None;
        }
        self.core_mut().dot.looked_up = Some(context.clone());
        let key = TunnelKeychain
            .get(&context.bot)
            .ok()
            .and_then(|k| RuntimeKey::parse(&k).ok())?;
        self.core_mut().dot.key = Some((context, key.clone()));
        Some(key)
    }

    /// Keeps a key the user just entered, for the settings now saved.
    fn keep_dot_key(&self, key: RuntimeKey) {
        let context = key_context(&self.meta());
        let mut core = self.core_mut();
        core.dot.looked_up = context.clone();
        core.dot.key = context.map(|c| (c, key));
    }

    /// Every tick: start or stop the helper, run the one automatic test
    /// and expire the code and any copied instructions.
    pub(super) fn sync_dot(&self) {
        let meta = self.meta();
        let running = self.worker_running();
        let wanted = match meta.dot_cloud.as_ref().and_then(|c| c.helper_tunnel()) {
            Some(tunnel) if meta.dot_events && running => {
                self.dot_key(&meta).map(|key| Wanted { tunnel, key })
            }
            _ => None,
        };
        self.core().dot.connector.want(wanted);

        let facts = self.dot_facts(&meta);
        let cloud_ok = matches!(
            facts.cloud,
            CloudLink::Connected | CloudLink::Own | CloudLink::NotSet
        );
        if facts.subscription != DotState::Verified {
            self.core_mut().dot.auto_tested = false;
        } else if cloud_ok
            && facts.probe == Probe::None
            && !facts.agent_replied
            && !self.core().dot.auto_tested
        {
            let sent = self
                .core_mut()
                .worker
                .as_mut()
                .is_some_and(|w| w.send_probe());
            self.core_mut().dot.auto_tested = sent;
        }
        let mut core = self.core_mut();
        if facts.subscription == DotState::Verified || core.dot.code_minutes_left().is_none() {
            core.dot.code_until = None;
        }
        core.dot.clip.expire();
    }

    /// Ends what one session showed: the code, copied instructions and the
    /// automatic test. On stop, turning Dot off, unpairing and quitting.
    pub(super) fn end_dot_session(&self) {
        let mut core = self.core_mut();
        core.dot.code_until = None;
        core.dot.auto_tested = false;
        core.dot.clip.wipe();
    }

    /// Removes the saved key for `bot` and forgets the one in memory; the
    /// helper stops on the next tick.
    pub(super) fn forget_dot_key(&self, bot: Option<&str>) -> Result<(), &'static str> {
        {
            let mut core = self.core_mut();
            core.dot.key = None;
            core.dot.looked_up = None;
            core.dot.connector.want(None);
        }
        match bot {
            Some(bot) => TunnelKeychain.delete(bot),
            None => Ok(()),
        }
    }

    /// Stops the helper before the app exits.
    pub(super) fn stop_dot_for_quit(&self) {
        self.end_dot_session();
        self.core_mut().dot.connector.stop();
    }

    /// What the page shows changes with these; part of the redraw check.
    pub(super) fn dot_signature(&self) -> String {
        let core = self.core();
        format!(
            "{:?}|{}|{:?}|{:?}|{:?}",
            core.dot.connector.phase(),
            core.dot.key.is_some(),
            core.dot.opened,
            core.dot.code_minutes_left(),
            core.dot.auto_tested,
        )
    }
}
