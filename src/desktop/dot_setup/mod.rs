//! The guided Dot setup: from what this Mac has observed, what is ready,
//! what is missing and the one next step. Pure, so every state is tested.
//!
//! Nothing here claims what wx2gpt cannot see: the plugin counts once the
//! user confirmed it, the cloud only from the helper's own report, and a
//! reply only once it was correlated or WeChat accepted it.

mod instructions;

pub use instructions::{instructions, wechat_test, ACTIVATION_MINUTES};

use crate::desktop::worker::{DotState, Probe};

/// Why cloud access is not working, as far as this Mac can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// This build has no connection helper.
    NoHelper,
    /// The app or its helper changed after it was installed.
    Changed,
    /// The app's folder path cannot be used.
    AppLocation,
    /// The key was refused.
    KeyRejected,
    /// The key lacks the Tunnels permission.
    NoPermission,
    /// The Tunnel ID is not in the key's workspace.
    TunnelNotFound,
    /// OpenAI could not be reached.
    Unreachable,
    /// The helper kept stopping.
    KeptStopping,
}

/// How this Mac reaches Dot's cloud side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudLink {
    /// Not set up.
    NotSet,
    /// The user runs their own tunnel.
    Own,
    /// Set up, but the key was not saved and wx2gpt restarted.
    NeedsKey,
    Connecting,
    Connected,
    Problem(Problem),
}

/// Everything the page knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub paired: bool,
    pub dot_on: bool,
    /// The WeChat connection (the worker) is running.
    pub wechat: bool,
    pub cloud: CloudLink,
    /// Confirmed by the user, never detected.
    pub plugin_ready: bool,
    pub subscription: DotState,
    /// Instructions with a code were shown and have not expired.
    pub code_pending: bool,
    pub probe: Probe,
    /// The agent answered a request or the test with a matching reply.
    pub agent_replied: bool,
    /// WeChat accepted a Dot reply.
    pub wechat_replied: bool,
}

/// The one next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Pair,
    TurnOn,
    StartWeChat,
    SetUpCloud,
    EnterKey,
    Connecting,
    FixCloud(Problem),
    AddPlugin,
    /// Give Dot the instructions; `waiting` once shown, `expired` after an
    /// earlier subscription ran out.
    Subscribe {
        waiting: bool,
        expired: bool,
    },
    Testing,
    TestFailed,
    TryWeChat,
    Ready,
}

pub fn next(f: &Facts) -> Step {
    if !f.paired {
        return Step::Pair;
    }
    if !f.dot_on {
        return Step::TurnOn;
    }
    if !f.wechat {
        return Step::StartWeChat;
    }
    let verified = f.subscription == DotState::Verified;
    match f.cloud {
        CloudLink::Problem(p) => return Step::FixCloud(p),
        CloudLink::NeedsKey => return Step::EnterKey,
        CloudLink::Connecting => return Step::Connecting,
        // A subscription verified before this setup existed (an earlier
        // version, an own tunnel) needs no new setup.
        CloudLink::NotSet if !verified => return Step::SetUpCloud,
        _ => {}
    }
    if !verified {
        if !f.plugin_ready {
            return Step::AddPlugin;
        }
        return Step::Subscribe {
            waiting: f.code_pending,
            expired: f.subscription == DotState::Expired,
        };
    }
    if f.wechat_replied {
        return Step::Ready;
    }
    if f.agent_replied {
        return Step::TryWeChat;
    }
    match f.probe {
        Probe::Failed => Step::TestFailed,
        _ => Step::Testing,
    }
}

/// One line of the checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    WeChat,
    LocalAccess,
    CloudAccess,
    Plugin,
    Subscription,
    Test,
    WeChatReply,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Done,
    /// In progress now.
    Now,
    Problem,
    Todo,
}

pub fn checklist(f: &Facts) -> [(Item, Mark); 7] {
    let mark = |done: bool| if done { Mark::Done } else { Mark::Todo };
    let verified = f.subscription == DotState::Verified;
    let cloud = match f.cloud {
        CloudLink::Connected | CloudLink::Own => Mark::Done,
        CloudLink::NotSet => mark(verified),
        CloudLink::Connecting => Mark::Now,
        CloudLink::NeedsKey => Mark::Todo,
        CloudLink::Problem(_) => Mark::Problem,
    };
    let subscription = match f.subscription {
        DotState::Verified => Mark::Done,
        _ if f.code_pending => Mark::Now,
        DotState::Expired => Mark::Problem,
        _ => Mark::Todo,
    };
    let test = match f.probe {
        _ if f.agent_replied => Mark::Done,
        Probe::Sent => Mark::Now,
        Probe::Failed => Mark::Problem,
        _ => Mark::Todo,
    };
    [
        (Item::WeChat, mark(f.wechat)),
        (Item::LocalAccess, mark(f.dot_on)),
        (Item::CloudAccess, cloud),
        (Item::Plugin, mark(f.plugin_ready || verified)),
        (Item::Subscription, subscription),
        (Item::Test, test),
        (Item::WeChatReply, mark(f.wechat_replied)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start() -> Facts {
        Facts {
            paired: true,
            dot_on: true,
            wechat: true,
            cloud: CloudLink::NotSet,
            plugin_ready: false,
            subscription: DotState::Off,
            code_pending: false,
            probe: Probe::None,
            agent_replied: false,
            wechat_replied: false,
        }
    }

    #[test]
    fn the_steps_follow_in_order_with_one_next_action() {
        let mut f = start();
        f.paired = false;
        assert_eq!(next(&f), Step::Pair);
        f.paired = true;
        f.dot_on = false;
        assert_eq!(next(&f), Step::TurnOn);
        f.dot_on = true;
        f.wechat = false;
        assert_eq!(next(&f), Step::StartWeChat);
        f.wechat = true;
        assert_eq!(next(&f), Step::SetUpCloud);
        f.cloud = CloudLink::Connecting;
        assert_eq!(next(&f), Step::Connecting);
        f.cloud = CloudLink::Connected;
        assert_eq!(next(&f), Step::AddPlugin);
        f.plugin_ready = true;
        assert_eq!(
            next(&f),
            Step::Subscribe {
                waiting: false,
                expired: false
            }
        );
        f.code_pending = true;
        assert_eq!(
            next(&f),
            Step::Subscribe {
                waiting: true,
                expired: false
            }
        );
        f.subscription = DotState::Verified;
        f.code_pending = false;
        assert_eq!(next(&f), Step::Testing);
        f.probe = Probe::Failed;
        assert_eq!(next(&f), Step::TestFailed);
        f.probe = Probe::Ok;
        f.agent_replied = true;
        assert_eq!(next(&f), Step::TryWeChat);
        f.wechat_replied = true;
        assert_eq!(next(&f), Step::Ready);
    }

    #[test]
    fn a_mac_online_is_not_dot_ready() {
        // WeChat connected and Dot on, nothing else: not ready anywhere.
        let f = start();
        let marks = checklist(&f);
        assert_eq!(marks[0], (Item::WeChat, Mark::Done));
        assert!(
            marks[2..].iter().all(|(_, m)| *m == Mark::Todo),
            "{marks:?}"
        );
        assert_ne!(next(&f), Step::Ready);
    }

    #[test]
    fn cloud_problems_come_first_and_say_which() {
        let mut f = start();
        f.subscription = DotState::Verified;
        for p in [
            Problem::KeyRejected,
            Problem::NoHelper,
            Problem::TunnelNotFound,
        ] {
            f.cloud = CloudLink::Problem(p);
            assert_eq!(next(&f), Step::FixCloud(p));
            assert_eq!(checklist(&f)[2].1, Mark::Problem);
        }
        f.cloud = CloudLink::NeedsKey;
        assert_eq!(next(&f), Step::EnterKey);
    }

    #[test]
    fn an_earlier_verified_subscription_skips_setup() {
        let mut f = start();
        f.subscription = DotState::Verified;
        assert_eq!(next(&f), Step::Testing);
        let marks = checklist(&f);
        assert_eq!(marks[2].1, Mark::Done);
        assert_eq!(marks[3].1, Mark::Done);
        // Own tunnel: the plugin still needs the user's word before a code.
        let mut own = start();
        own.cloud = CloudLink::Own;
        assert_eq!(next(&own), Step::AddPlugin);
    }

    #[test]
    fn an_expired_subscription_asks_for_new_instructions() {
        let mut f = start();
        f.cloud = CloudLink::Connected;
        f.plugin_ready = true;
        f.subscription = DotState::Expired;
        assert_eq!(
            next(&f),
            Step::Subscribe {
                waiting: false,
                expired: true
            }
        );
        assert_eq!(checklist(&f)[4].1, Mark::Problem);
    }

    #[test]
    fn only_a_matching_reply_marks_the_test_done() {
        let mut f = start();
        f.subscription = DotState::Verified;
        f.probe = Probe::Sent;
        assert_eq!(checklist(&f)[5].1, Mark::Now);
        assert_eq!(next(&f), Step::Testing);
        // A WeChat request answered counts like the test.
        f.probe = Probe::None;
        f.agent_replied = true;
        assert_eq!(checklist(&f)[5].1, Mark::Done);
        assert_eq!(checklist(&f)[6].1, Mark::Todo);
    }
}
