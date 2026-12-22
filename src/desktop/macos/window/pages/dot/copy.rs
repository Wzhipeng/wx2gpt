//! The Dot page's words: the one next step and each checklist line, in
//! plain language. No commands, JSON or webhook details as the main text.

use objc2::sel;

use crate::desktop::dot_setup::{wechat_test, CloudLink, Facts, Item, Mark, Problem, Step};
use crate::desktop::macos::localization::{english, say};
use crate::desktop::macos::window::controls::Action;
use crate::desktop::macos::window::widgets::Kind;
use crate::desktop::worker::DotState;

/// The next step: what to do and the buttons for it, the first one main.
pub(super) struct Next {
    pub title: &'static str,
    pub body: String,
    /// Permissions and help, shown smaller under the body.
    pub help: Option<&'static str>,
    /// Exact text to copy, such as the WeChat test message.
    pub command: Option<String>,
    pub actions: Vec<Action>,
}

fn act(
    title: &'static str,
    symbol: &'static str,
    kind: Kind,
    action: objc2::runtime::Sel,
) -> Action {
    Action {
        title,
        symbol: Some(symbol),
        kind,
        action,
        enabled: true,
    }
}

fn change_key() -> Action {
    act(
        say("Edit Connection…", "修改连接信息…"),
        "key",
        Kind::Secondary,
        sel!(enterDotCloud:),
    )
}

fn try_again(kind: Kind) -> Action {
    act(
        say("Try Again", "重试"),
        "arrow.clockwise",
        kind,
        sel!(retryDotCloud:),
    )
}

fn own_tunnel() -> Action {
    act(
        say("Use My Own Tunnel…", "自行管理隧道…"),
        "point.3.connected.trianglepath.dotted",
        Kind::Link,
        sel!(useOwnTunnel:),
    )
}

fn problem_text(p: Problem) -> (&'static str, &'static str) {
    match p {
        Problem::NoHelper => (
            say("This copy of wx2gpt can't connect Dot itself", "这个 wx2gpt 无法自动连接 Dot"),
            say(
                "It doesn't include the OpenAI connection helper. Install the official wx2gpt app, or use your own tunnel.",
                "它没有内置 OpenAI 连接助手。请安装官方 wx2gpt，或使用你自己的 Tunnel。",
            ),
        ),
        Problem::Changed => (
            say("wx2gpt was changed after installation", "wx2gpt 安装后被改动过"),
            say(
                "Its connection helper no longer matches. Reinstall wx2gpt, then try again.",
                "内置连接助手已不一致。请重新安装 wx2gpt 后重试。",
            ),
        ),
        Problem::AppLocation => (
            say("Move wx2gpt to Applications", "请把 wx2gpt 移到「应用程序」"),
            say(
                "Its current folder can't be used for Dot. Move wx2gpt to the Applications folder, reopen it, then try again.",
                "当前位置无法用于 Dot。把 wx2gpt 移到「应用程序」文件夹，重新打开后重试。",
            ),
        ),
        Problem::KeyRejected => (
            say("OpenAI didn't accept the key", "OpenAI 没有接受这个密钥"),
            say(
                "It may be revoked or mistyped. Create a new restricted key on the API keys page and enter it again.",
                "密钥可能已撤销或输错。请在 API keys 页面新建受限密钥后重新填写。",
            ),
        ),
        Problem::NoPermission => (
            say("The key can't use this tunnel", "密钥没有使用隧道的权限"),
            say(
                "Check that the key and tunnel belong to the same OpenAI organization. The key needs Tunnels Read and Use.",
                "请确认隧道和密钥属于同一个 OpenAI 组织，且密钥有 Tunnels 的 Read 和 Use 权限。",
            ),
        ),
        Problem::TunnelNotFound => (
            say("OpenAI can't find this tunnel", "OpenAI 找不到这条隧道"),
            say(
                "Check the Tunnel ID and select the same OpenAI organization for the tunnel and key.",
                "请检查隧道 ID，并确认隧道和密钥属于同一个 OpenAI 组织。",
            ),
        ),
        Problem::Unreachable => (
            say("OpenAI can't be reached right now", "暂时连不上 OpenAI"),
            say(
                "Check this Mac's internet connection. wx2gpt keeps trying for a while.",
                "请检查这台 Mac 的网络。wx2gpt 会继续尝试一段时间。",
            ),
        ),
        Problem::KeptStopping => (
            say("The connection kept stopping", "连接多次中断"),
            say(
                "wx2gpt stopped retrying. Check the internet connection, then try again.",
                "wx2gpt 已停止自动重试。请检查网络后重试。",
            ),
        ),
    }
}

pub(super) fn stage(step: Step) -> &'static str {
    match step {
        Step::Pair | Step::TurnOn | Step::StartWeChat => say("Before you start", "准备连接"),
        Step::SetUpCloud | Step::EnterKey | Step::Connecting | Step::FixCloud(_) => {
            say("Step 1 of 3", "第 1 步，共 3 步")
        }
        Step::AddPlugin => say("Step 2 of 3", "第 2 步，共 3 步"),
        Step::Subscribe { .. } => say("Step 3 of 3", "第 3 步，共 3 步"),
        Step::Testing | Step::TestFailed => say("Connection test", "连接测试"),
        Step::TryWeChat => say("Try it", "微信测试"),
        Step::Ready => say("Connected", "已连接"),
    }
}

pub(super) fn next(step: Step, minutes_left: Option<u64>) -> Next {
    let simple = |title, body: &str, actions| Next {
        title,
        body: body.to_owned(),
        help: None,
        command: None,
        actions,
    };
    match step {
        Step::Pair => simple(
            say("Pair WeChat first", "先绑定微信"),
            say("Scan the code with WeChat on your phone, then return here.", "用手机微信扫码绑定后，回到这里继续。"),
            vec![act(say("Pair WeChat…", "绑定微信…"), "qrcode", Kind::Primary, sel!(pair:))],
        ),
        Step::TurnOn => simple(
            say("Set up Dot", "开启 Dot"),
            say(
                "Only questions you send to Dot go to your cloud conversation. You’ll need access to OpenAI tunnels and ChatGPT plugins.",
                "只有发给 Dot 的问题会转到云端对话。你的账号需要能使用 OpenAI 隧道和 ChatGPT 自定义插件。",
            ),
            vec![act(say("Turn On Dot…", "开启 Dot…"), "power", Kind::Primary, sel!(toggleDotEvents:))],
        ),
        Step::StartWeChat => simple(
            say("Connect WeChat first", "先连接微信"),
            say("Keep wx2gpt connected to WeChat while using Dot.", "使用 Dot 时，请保持 wx2gpt 与微信的连接。"),
            vec![act(say("Connect WeChat", "连接微信"), "play.fill", Kind::Primary, sel!(startWorker:))],
        ),
        Step::SetUpCloud => Next {
            title: say("Connect this Mac to OpenAI", "将这台 Mac 连接到 OpenAI"),
            body: say(
                "Copy a Tunnel ID and a restricted API key from OpenAI. The next window has a link for each.",
                "需要从 OpenAI 复制隧道 ID 和受限密钥。点下方按钮，按提示分别打开官网获取。",
            ).to_owned(),
            help: None,
            command: None,
            actions: vec![act(say("Set Up Connection…", "设置连接…"), "link", Kind::Primary, sel!(enterDotCloud:))],
        },
        Step::EnterKey => simple(
            say("Enter the key again", "请重新填写密钥"),
            say(
                "The key was kept only until wx2gpt quit. Enter it again, or save it in the Keychain this time.",
                "密钥只保存到 wx2gpt 退出为止。请重新填写，或这次存入钥匙串。",
            ),
            vec![
                act(say("Enter Key…", "填写密钥…"), "key", Kind::Primary, sel!(enterDotCloud:)),
                act(say("Disconnect…", "断开…"), "xmark.circle", Kind::Link, sel!(disconnectDotCloud:)),
            ],
        ),
        Step::Connecting => simple(
            say("Connecting to OpenAI…", "正在连接 OpenAI…"),
            say(
                "The connection helper is starting. This usually takes a few seconds.",
                "连接助手正在启动，通常需要几秒钟。",
            ),
            vec![change_key()],
        ),
        Step::FixCloud(p) => {
            let (title, body) = problem_text(p);
            let actions = match p {
                Problem::KeyRejected | Problem::NoPermission | Problem::TunnelNotFound => {
                    vec![
                        act(say("Edit Connection…", "修改连接信息…"), "key", Kind::Primary, sel!(enterDotCloud:)),
                        try_again(Kind::Link),
                    ]
                }
                Problem::Unreachable | Problem::KeptStopping => vec![try_again(Kind::Primary), change_key()],
                Problem::NoHelper | Problem::Changed | Problem::AppLocation => {
                    vec![try_again(Kind::Primary), own_tunnel()]
                }
            };
            Next {
                title,
                body: body.to_owned(),
                help: None,
                command: None,
                actions,
            }
        }
        Step::AddPlugin => Next {
            title: say("Enable the wx2gpt plugin in Dot", "在 Dot 里启用 wx2gpt 插件"),
            body: say(
                "1. In ChatGPT Plugins, choose Add → Add custom MCP server. Name it wx2gpt.\n2. Select Tunnel and your tunnel. Choose No authentication for this server.\n3. Review the notice, then choose Create as a plugin → Connect wx2gpt.",
                "1. 点 Add → Add custom MCP server，名称填 wx2gpt。\n2. 选 Tunnel 和刚建的隧道。认证选 No authentication。\n3. 核对提示后勾选，点 Create as a plugin → Connect wx2gpt。",
            ).to_owned(),
            help: Some(say(
                "The tunnel handles access. Use the same account as your Dot. No changes to local Codex settings are needed.",
                "由隧道验证连接。用你平时打开 Dot 的账号，无需修改本机 Codex 设置。",
            )),
            command: None,
            actions: vec![
                act(say("Open ChatGPT Plugins", "打开 ChatGPT 插件页"), "safari", Kind::Primary, sel!(openDotPlugins:)),
                act(say("Plugin Connected…", "已连接插件…"), "checkmark", Kind::Secondary, sel!(confirmDotPlugin:)),
            ],
        },
        Step::Subscribe { waiting, expired } => {
            let body = if waiting {
                let left = minutes_left.unwrap_or(1);
                if english() {
                    format!("Send the full message to Dot. It expires in about {left} min. If you’ve sent it, wait here for confirmation.")
                } else {
                    format!("请把整条消息发给云端 Dot，约 {left} 分钟内有效。已发送的话，请等待验证。")
                }
            } else if expired {
                say(
                    "The connection expired after 24 hours without renewal. Send Dot a new connection message.",
                    "订阅在 24 小时内没有续期，已经失效。请给 Dot 发送新的连接消息。",
                )
                .to_owned()
            } else {
                say(
                    "Generate a message and send it to the cloud Dot conversation where you enabled wx2gpt. Keep your API key private.",
                    "生成并复制连接消息，发到刚才启用插件的云端 Dot 对话。不要发送 API 密钥。",
                )
                .to_owned()
            };
            Next {
                help: None,
                title: if waiting {
                    say("Waiting for Dot…", "正在等待 Dot…")
                } else {
                    say("Connect your Dot conversation", "连接你的 Dot 对话")
                },
                body,
                command: None,
                actions: vec![act(
                    if waiting || expired {
                        say("New Connection Message…", "重新生成连接消息…")
                    } else {
                        say("Create Connection Message…", "生成连接消息…")
                    },
                    "text.bubble",
                    if waiting { Kind::Secondary } else { Kind::Primary },
                    sel!(showDotCode:),
                )],
            }
        }
        Step::Testing => simple(
            say("Checking that Dot answers…", "正在确认 Dot 能回复…"),
            say(
                "The test stays between this Mac and Dot. A reply can take up to 10 minutes.",
                "测试只在本机和 Dot 之间进行，不会发到微信。最多等待 10 分钟。",
            ),
            Vec::new(),
        ),
        Step::TestFailed => simple(
            say("Dot didn't answer the test", "Dot 没有回复测试"),
            say(
                "Check that the plugin is on, then test again. If you switched Dot conversations, reconnect.",
                "确认 Dot 对话已启用插件，再点「重新测试」。若已换对话，请重新连接。",
            ),
            vec![
                act(say("Test Again", "重新测试"), "antenna.radiowaves.left.and.right", Kind::Primary, sel!(testDot:)),
                act(say("Reconnect Dot…", "重新连接 Dot…"), "link", Kind::Secondary, sel!(reconnectDot:)),
            ],
        ),
        Step::TryWeChat => Next {
            title: say("Try it from WeChat", "在微信里试一试"),
            body: say(
                "Dot answered the test. Send this in your WeChat chat with wx2gpt:",
                "Dot 已回复测试。请在微信里与 wx2gpt 的聊天中发送：",
            )
            .to_owned(),
            help: None,
            command: Some(wechat_test(english()).to_owned()),
            actions: Vec::new(),
        },
        Step::Ready => Next {
            title: say("Dot is ready", "Dot 已就绪"),
            body: say(
                "Send /dot and your question in WeChat, or use Menu › Dot. Only the messages you send to Dot are passed to it.",
                "在微信里发送 /dot 加问题，或使用「菜单 › Dot」。只有你发给 Dot 的消息才会转给它。",
            )
            .to_owned(),
            help: None,
            command: Some(wechat_test(english()).to_owned()),
            actions: Vec::new(),
        },
    }
}

/// Until the worker acknowledges a reconnect, avoid issuing another one
/// or offering a code for a subscription that is still active.
pub(super) fn recovery(state: crate::desktop::worker::Reconnect) -> Next {
    use crate::desktop::worker::Reconnect;
    let mut page = next(Step::TestFailed, None);
    match state {
        Reconnect::Pending => {
            page.title = say("Reconnecting Dot…", "正在重新连接 Dot…");
            page.body = say(
                "Wait for the option to create a new connection message.",
                "请稍等，下一步将生成新的连接消息。",
            )
            .into();
            page.actions.clear();
        }
        Reconnect::Failed => {
            page.title = say("Couldn’t reset the connection", "未能重置连接");
            page.body = say(
                "Check Keychain access and file permissions, then reconnect.",
                "请检查钥匙串和文件访问权限，再点「重新连接 Dot」。",
            )
            .into();
        }
        Reconnect::Idle => {}
    }
    page
}

/// A checklist line: its title and what was observed.
pub(super) fn row(
    item: Item,
    mark: Mark,
    f: &Facts,
    online: bool,
    minutes_left: Option<u64>,
) -> (&'static str, String) {
    let line = |s: &str| s.to_owned();
    match item {
        Item::WeChat => (
            say("WeChat connection", "微信连接"),
            line(match (f.wechat, online) {
                (true, true) => say("Connected on this Mac.", "已在这台 Mac 上连接。"),
                (true, false) => say(
                    "Started, but WeChat is offline for now.",
                    "微信暂时离线，正在等待连接。",
                ),
                _ => say("Not started.", "未开始。"),
            }),
        ),
        Item::LocalAccess => (
            say("Dot on this Mac", "Dot 功能"),
            line(if f.dot_on {
                say(
                    "On. Only the messages you send to Dot are passed to it.",
                    "已开启。只有你发给 Dot 的消息才会转给它。",
                )
            } else {
                say("Off.", "未开启。")
            }),
        ),
        Item::CloudAccess => (
            say("Cloud connection", "云端连接"),
            line(match (f.cloud, mark) {
                (CloudLink::Connected, _) => {
                    say("Connected through the OpenAI helper.", "已连接到 OpenAI。")
                }
                (CloudLink::Own, _) => say(
                    "Your own tunnel. wx2gpt doesn't check it.",
                    "隧道由你管理，wx2gpt 不检查连接。",
                ),
                (CloudLink::NotSet, Mark::Done) => say("Set up earlier.", "之前已设置。"),
                (CloudLink::Connecting, _) => say("Connecting…", "正在连接…"),
                (CloudLink::NeedsKey, _) => say("Needs the key again.", "需要重新填写密钥。"),
                (CloudLink::Problem(p), _) => problem_text(p).0,
                (CloudLink::NotSet, _) => say("Not set up.", "未设置。"),
            }),
        ),
        Item::Plugin => (
            say("wx2gpt plugin in ChatGPT", "ChatGPT 中的 wx2gpt 插件"),
            line(if f.plugin_ready {
                say("You confirmed it is on.", "你已确认开启。")
            } else if mark == Mark::Done {
                say(
                    "Working with the earlier subscription.",
                    "随之前的订阅可用。",
                )
            } else {
                say(
                    "Not confirmed. wx2gpt can't detect it.",
                    "未确认，wx2gpt 无法自动检测。",
                )
            }),
        ),
        Item::Subscription => (
            say("Dot subscription", "Dot 订阅"),
            match (f.subscription, mark) {
                (DotState::Verified, _) => line(say(
                    "Verified. Dot renews it within 24 hours.",
                    "已验证，Dot 需在 24 小时内续期。",
                )),
                (_, Mark::Now) => {
                    let left = minutes_left.unwrap_or(1);
                    if english() {
                        format!("Waiting for Dot. The code works about {left} more min.")
                    } else {
                        format!("等待 Dot 确认，连接消息约 {left} 分钟内有效。")
                    }
                }
                (DotState::Expired, _) => line(say("Expired.", "已失效。")),
                _ => line(say("Not yet.", "尚未订阅。")),
            },
        ),
        Item::Test => (
            say("Dot's answer", "Dot 的回复"),
            line(match mark {
                Mark::Done => say(
                    "Dot answered with a matching reply.",
                    "Dot 已给出对应的回复。",
                ),
                Mark::Now => say("Test sent. Waiting for Dot.", "测试已发送，正在等待 Dot。"),
                Mark::Problem => say("No answer in time.", "没有及时回复。"),
                Mark::Todo => say("Not tested yet.", "尚未测试。"),
            }),
        ),
        Item::WeChatReply => (
            say("Reply in WeChat", "微信中的回复"),
            line(if f.wechat_replied {
                say(
                    "WeChat accepted a Dot reply. That doesn't show it was read.",
                    "微信已接收一条 Dot 回复（不代表已读）。",
                )
            } else {
                say(
                    "Not yet. Send a /dot message in WeChat.",
                    "尚未收到。请在微信里发一条 /dot 消息。",
                )
            }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_entry_to_the_guided_form() {
        let setup = next(Step::SetUpCloud, None);
        assert_eq!(setup.actions.len(), 1);
        assert_eq!(setup.actions[0].action, sel!(enterDotCloud:));
        assert!(setup.actions[0].kind == Kind::Primary);
        let plugin = next(Step::AddPlugin, None);
        assert_eq!(plugin.actions[0].action, sel!(openDotPlugins:));
        assert_eq!(plugin.actions[1].action, sel!(confirmDotPlugin:));
        assert!(plugin.actions[1].kind == Kind::Secondary);
        assert_ne!(stage(Step::SetUpCloud), stage(Step::AddPlugin));
        assert!(next(Step::Testing, None).command.is_none());
        assert!(next(Step::TryWeChat, None).command.is_some());
    }
    #[test]
    fn a_failed_test_cannot_offer_an_activation_for_a_live_subscription() {
        let failed = next(Step::TestFailed, None);
        assert_eq!(failed.actions[0].action, sel!(testDot:));
        assert_eq!(failed.actions[1].action, sel!(reconnectDot:));
        assert!(!failed
            .actions
            .iter()
            .any(|action| action.action == sel!(showDotCode:)));
    }
}
