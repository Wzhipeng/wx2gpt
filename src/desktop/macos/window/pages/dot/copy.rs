//! The Dot page's words: the one next step and each checklist line, in
//! plain language. No commands, JSON or webhook details as the main text.

use objc2::sel;

use crate::desktop::dot_setup::{wechat_test, CloudLink, Facts, Item, Mark, Problem, Step};
use crate::desktop::macos::dot::Opened;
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
        say("Change Tunnel ID or Key…", "更改 Tunnel ID 或密钥…"),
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
        say("Use My Own Tunnel…", "使用自己的 Tunnel…"),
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
            say("The key can't use this tunnel", "这个密钥无权使用该 Tunnel"),
            say(
                "Give the key Tunnels Read and Use, in the same personal workspace as the tunnel. If you can't, ask your workspace owner; wx2gpt never needs an admin key.",
                "请给密钥 Tunnels 的 Read 和 Use 权限，且与 Tunnel 在同一个个人工作区。如果无法设置，请联系工作区所有者；wx2gpt 不需要管理员密钥。",
            ),
        ),
        Problem::TunnelNotFound => (
            say("OpenAI can't find this tunnel", "OpenAI 找不到这个 Tunnel"),
            say(
                "Check the Tunnel ID, and that the tunnel and the key are in the same workspace.",
                "请检查 Tunnel ID，并确认 Tunnel 和密钥在同一个工作区。",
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

/// The cloud setup's buttons: whichever page comes next is the main one.
fn cloud_actions(opened: Opened) -> Vec<Action> {
    let tunnels = act(
        say("Open Tunnels", "打开 Tunnels"),
        "safari",
        Kind::Secondary,
        sel!(openDotTunnels:),
    );
    let keys = act(
        say("Open API Keys", "打开 API keys"),
        "safari",
        Kind::Secondary,
        sel!(openDotKeys:),
    );
    let enter = act(
        say("Enter Key and Tunnel ID…", "填写密钥和 Tunnel ID…"),
        "key",
        Kind::Secondary,
        sel!(enterDotCloud:),
    );
    let mut actions = vec![tunnels, keys, enter];
    let main = if !opened.tunnels {
        0
    } else if !opened.keys {
        1
    } else {
        2
    };
    actions[main].kind = Kind::Primary;
    let first = actions.remove(main);
    actions.insert(0, first);
    actions.push(own_tunnel());
    actions
}

pub(super) fn next(step: Step, minutes_left: Option<u64>, opened: Opened) -> Next {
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
            say(
                "Dot answers the messages you send in WeChat, so this Mac needs your WeChat first.",
                "Dot 回答你在微信里发的消息，所以这台 Mac 需要先绑定你的微信。",
            ),
            vec![act(say("Pair WeChat…", "绑定微信…"), "qrcode", Kind::Primary, sel!(pair:))],
        ),
        Step::TurnOn => simple(
            say("Ask your own Dot from WeChat", "在微信里问你自己的 Dot"),
            say(
                "Ask in WeChat and your own Dot in ChatGPT answers there. Only the messages you send to Dot are passed to it. It's off until you turn it on; you sign in to OpenAI yourself.",
                "在微信里提问，你在 ChatGPT 里的 Dot 会在微信回答。只有你发给 Dot 的消息才会转给它。默认关闭，需要你自己登录 OpenAI。",
            ),
            vec![act(say("Turn On Dot…", "开启 Dot…"), "power", Kind::Primary, sel!(toggleDotEvents:))],
        ),
        Step::StartWeChat => simple(
            say("Start the WeChat connection", "开始微信连接"),
            say(
                "Dot works while wx2gpt is connected to WeChat on this Mac.",
                "wx2gpt 在这台 Mac 上连接微信时，Dot 才能使用。",
            ),
            vec![act(say("Start", "开始连接"), "play.fill", Kind::Primary, sel!(startWorker:))],
        ),
        Step::SetUpCloud => Next {
            title: say("Connect Dot to this Mac", "把 Dot 连到这台 Mac"),
            body: say(
                "Dot runs at OpenAI and reaches this Mac through a tunnel. Sign in yourself, in the same personal workspace you use for Dot:\n\
                 1. Tunnels: create a tunnel named wx2gpt. Keep that tab open.\n\
                 2. API keys, in a new tab: create a restricted key and copy it.\n\
                 3. Enter the key here first, then go back and copy the Tunnel ID.\n\
                 wx2gpt then starts the official OpenAI connection helper for you.",
                "Dot 运行在 OpenAI，通过 Tunnel 连到这台 Mac。请自己登录，并使用与 Dot 相同的个人工作区：\n\
                 1. 在 Tunnels 页面新建名为 wx2gpt 的 Tunnel，保持该标签页打开。\n\
                 2. 在新标签页打开 API keys，新建受限密钥并复制。\n\
                 3. 先在这里填写密钥，再回到 Tunnels 页面复制 Tunnel ID。\n\
                 之后 wx2gpt 会替你启动 OpenAI 官方连接助手。",
            )
            .to_owned(),
            help: Some(say(
                "The key needs only Tunnels Read and Use; creating the tunnel needs Read and Manage. Never use an admin key, and don't reuse someone else's account. If you don't see these pages or options, ask your workspace owner.",
                "密钥只需 Tunnels 的 Read 和 Use；新建 Tunnel 需要 Read 和 Manage。不要使用管理员密钥，也不要借用他人账号。如果看不到这些页面或选项，请联系工作区所有者。",
            )),
            command: None,
            actions: cloud_actions(opened),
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
                        act(say("Change Tunnel ID or Key…", "更改 Tunnel ID 或密钥…"), "key", Kind::Primary, sel!(enterDotCloud:)),
                        act(say("Open API Keys", "打开 API keys"), "safari", Kind::Secondary, sel!(openDotKeys:)),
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
        Step::AddPlugin => {
            let open = act(say("Open ChatGPT Plugins", "打开 ChatGPT 插件"), "safari", Kind::Secondary, sel!(openDotPlugins:));
            let done = act(say("I've Turned It On…", "我已开启…"), "checkmark", Kind::Secondary, sel!(confirmDotPlugin:));
            let mut actions = if opened.plugins { vec![done, open] } else { vec![open, done] };
            actions[0].kind = Kind::Primary;
            Next {
                title: say("Add the wx2gpt plugin in ChatGPT", "在 ChatGPT 添加 wx2gpt 插件"),
                body: say(
                    "The plugin lets your Dot reach this Mac through the tunnel.\n\
                     1. Open ChatGPT Plugins and choose + › Add custom MCP server.\n\
                     2. Connection: Tunnel, then choose your wx2gpt tunnel.\n\
                     3. Create it as a plugin.\n\
                     4. Open the cloud Dot conversation you'll use and turn the plugin on there.",
                    "插件让你的 Dot 通过 Tunnel 连到这台 Mac。\n\
                     1. 打开 ChatGPT 插件页，选 + › Add custom MCP server。\n\
                     2. Connection 选 Tunnel，再选你的 wx2gpt Tunnel。\n\
                     3. 选 Create as a plugin。\n\
                     4. 打开要用的云端 Dot 对话，在里面开启这个插件。",
                )
                .to_owned(),
                help: Some(say(
                    "wx2gpt can't see your ChatGPT account, so confirm here when you're done. Some accounts need Work Cloud for custom plugins.",
                    "wx2gpt 看不到你的 ChatGPT 账号，完成后请在这里确认。部分账号需要 Work Cloud 才能添加自定义插件。",
                )),
                command: None,
                actions,
            }
        }
        Step::Subscribe { waiting, expired } => {
            let body = if waiting {
                let left = minutes_left.unwrap_or(1);
                if english() {
                    format!("Paste the instructions into your cloud Dot conversation with the wx2gpt plugin on. Waiting for Dot to subscribe; the code works for about {left} more min. If Dot reports a problem, create new instructions.")
                } else {
                    format!("请把说明粘贴到已开启 wx2gpt 插件的云端 Dot 对话。正在等待 Dot 订阅，激活码约还有 {left} 分钟有效。如果 Dot 提示出错，请重新生成说明。")
                }
            } else if expired {
                say(
                    "The subscription ended because it wasn't renewed within 24 hours. Give your Dot conversation new instructions.",
                    "订阅在 24 小时内没有续期，已经失效。请给 Dot 对话新的说明。",
                )
                .to_owned()
            } else {
                say(
                    "Choose the cloud Dot conversation that WeChat should reach, with the wx2gpt plugin on. wx2gpt creates one message with a one-time code; paste it there, not into WeChat or a local Codex project.",
                    "选一个让微信连接、并已开启 wx2gpt 插件的云端 Dot 对话。wx2gpt 会生成一条带一次性激活码的消息，请粘贴到那里，不要发到微信或本地 Codex 项目。",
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
                        say("Create New Instructions…", "重新生成说明…")
                    } else {
                        say("Create Instructions…", "生成说明…")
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
                "One test request went to Dot. Its answer stays on this Mac; nothing goes to WeChat.",
                "已向 Dot 发送一次测试，回复只留在本机，不会发到微信。",
            ),
            Vec::new(),
        ),
        Step::TestFailed => simple(
            say("Dot didn't answer the test", "Dot 没有回复测试"),
            say(
                "Check that the plugin is on in that Dot conversation and that the instructions were pasted there, then test again.",
                "请确认那个 Dot 对话里已开启插件，并已粘贴说明，然后重新测试。",
            ),
            vec![
                act(say("Test Again", "重新测试"), "antenna.radiowaves.left.and.right", Kind::Primary, sel!(testDot:)),
                act(say("Create New Instructions…", "重新生成说明…"), "text.bubble", Kind::Secondary, sel!(showDotCode:)),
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
                    "已开始，但微信暂时离线。",
                ),
                _ => say("Not started.", "未开始。"),
            }),
        ),
        Item::LocalAccess => (
            say("Dot on this Mac", "本机 Dot"),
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
                (CloudLink::Connected, _) => say(
                    "Connected through the OpenAI helper.",
                    "已通过 OpenAI 连接助手连接。",
                ),
                (CloudLink::Own, _) => say(
                    "Your own tunnel. wx2gpt doesn't check it.",
                    "你自己的 Tunnel，wx2gpt 不检查它。",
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
                        format!("正在等待 Dot，激活码约还有 {left} 分钟有效。")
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

    fn order(opened: Opened) -> Vec<objc2::runtime::Sel> {
        cloud_actions(opened).iter().map(|a| a.action).collect()
    }

    #[test]
    fn the_next_page_to_open_is_the_main_button() {
        let mut opened = Opened::default();
        assert_eq!(order(opened)[0], sel!(openDotTunnels:));
        opened.tunnels = true;
        assert_eq!(order(opened)[0], sel!(openDotKeys:));
        opened.keys = true;
        assert_eq!(order(opened)[0], sel!(enterDotCloud:));
        for opened in [Opened::default(), opened] {
            let actions = cloud_actions(opened);
            let main: Vec<_> = actions.iter().filter(|a| a.kind == Kind::Primary).collect();
            assert_eq!(main.len(), 1);
            assert_eq!(actions.last().map(|a| a.action), Some(sel!(useOwnTunnel:)));
        }
    }

    #[test]
    fn plugin_step_opens_the_page_before_confirming() {
        let first = |plugins| {
            let opened = Opened {
                plugins,
                ..Opened::default()
            };
            next(Step::AddPlugin, None, opened).actions[0].action
        };
        assert_eq!(first(false), sel!(openDotPlugins:));
        assert_eq!(first(true), sel!(confirmDotPlugin:));
    }
}
