//! What the Dot page's buttons do. Every change that matters asks first;
//! nothing is opened, copied or sent without a click.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSURL;

use crate::desktop::dot_setup::{instructions, next, Step, ACTIVATION_MINUTES};
use crate::desktop::macos::localization::{english, say};
use crate::desktop::macos::sheet::{Answer, Field, Intent, Invalid, Sheet, Tone};
use crate::desktop::macos::{ns, Controller};
use crate::desktop::tunnel::{KeyProblem, RuntimeKey, TunnelId};
use crate::desktop::worker::DotState;
use crate::desktop::{DotCloud, DotKeychain, Secrets, TunnelKeychain};
use crate::dot::events;
use crate::platform;

/// The only pages the Dot setup opens, and only when clicked.
pub(in crate::desktop::macos) const TUNNELS_PAGE: &str =
    "https://platform.openai.com/settings/organization/tunnels";
pub(in crate::desktop::macos) const KEYS_PAGE: &str =
    "https://platform.openai.com/settings/organization/api-keys";
pub(in crate::desktop::macos) const PLUGINS_PAGE: &str = "https://chatgpt.com/plugins";

const ACTIVATION_MS: u64 = ACTIVATION_MINUTES * 60 * 1000;

/// The command an own tunnel runs: this app's events server.
pub(in crate::desktop::macos) fn server_command() -> String {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt".into());
    format!("{exe} dot-events")
}

impl Controller {
    /// Opens one of the fixed setup pages in the default browser, and
    /// shows the address instead when that fails.
    pub(in crate::desktop::macos) fn open_dot_page(&self, url: &'static str) {
        let opened = NSURL::URLWithString(&ns(url))
            .is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u));
        if opened {
            let mut core = self.core_mut();
            let seen = &mut core.dot.opened;
            match url {
                TUNNELS_PAGE => seen.tunnels = true,
                KEYS_PAGE => seen.keys = true,
                _ => seen.plugins = true,
            }
        } else {
            let sheet = Sheet::new(say("The page didn't open", "页面没有打开"))
                .subtitle(say(
                    "Open this address in your browser yourself.",
                    "请在浏览器里自行打开这个地址。",
                ))
                .exact(say("Address", "地址"), url.to_owned())
                .primary(say("OK", "好"), Intent::Confirm);
            self.show(sheet);
        }
        self.refresh_menu(true);
    }

    /// What the running connection reports, `Off` when it isn't running.
    fn dot_state(&self) -> DotState {
        self.core()
            .worker
            .as_ref()
            .map(|w| w.dot().state)
            .unwrap_or_default()
    }

    /// A verified subscription, or instructions whose code still works, in
    /// any state: what a new target ends, so the user is asked first.
    fn dot_subscription_live(&self) -> bool {
        self.dot_state() == DotState::Verified || self.core().dot.code_minutes_left().is_some()
    }

    /// Known to hold nothing to remove: waiting for a first subscription,
    /// with no working code. Anything else (starting, expired, verified,
    /// a live code) goes through removal.
    fn dot_known_empty(&self) -> bool {
        self.dot_state() == DotState::Waiting && self.core().dot.code_minutes_left().is_none()
    }

    /// Removes the Dot subscription. The app state is borrowed only to read
    /// the folder, so callers may change it right after.
    fn purge_dot_subscription(&self) -> Result<(), &'static str> {
        let dir = self.core().desktop.dir().to_owned();
        events::purge(&dir, &DotKeychain, None)
    }

    /// Changes where Dot connects: the old subscription is removed first,
    /// with the connection paused, so /dot never reaches the earlier target.
    fn change_dot_target(&self, change: impl FnOnce() -> Result<(), &'static str>) {
        let was_running = self.worker_running();
        if was_running && self.dot_known_empty() {
            // Nothing to end, as on a first setup: WeChat keeps running.
            let r = change();
            self.report(r);
            self.refresh_menu(true);
            return;
        }
        if was_running {
            self.stop_worker();
        }
        let r = self.purge_dot_subscription().and_then(|()| change());
        self.end_dot_session();
        self.report(r);
        if was_running {
            self.start_worker();
        } else {
            self.refresh_menu(true);
        }
    }

    pub(in crate::desktop::macos) fn toggle_dot_events(&self) {
        let meta = self.meta();
        let Some(bot) = meta.binding.as_ref().map(|b| b.bot.clone()) else {
            return;
        };
        let enable = !meta.dot_events;
        let sheet = if enable {
            Sheet::new(say("Turn on Dot on this Mac?", "在这台 Mac 上开启 Dot？"))
                .subtitle(say(
                    "Ask your own Dot from WeChat. You sign in to OpenAI yourself, with the same personal workspace you use for Dot; nothing is shared with another account.",
                    "在微信里问你自己的 Dot。你需自己登录 OpenAI，并使用与 Dot 相同的个人工作区；不会与其他账号共用。",
                ))
                .callout(
                    Tone::Warning,
                    say(
                        "What you send to Dot goes to OpenAI as typed",
                        "发给 Dot 的内容会原样传到 OpenAI",
                    ),
                    say(
                        "Only what you send to Dot from WeChat. Nothing else from WeChat or Codex.",
                        "仅限你从微信发给 Dot 的内容，不含微信或 Codex 的其他内容。",
                    ),
                )
                .fact(
                    say("This Mac", "本机"),
                    say(
                        "Accepts one subscription from your own Dot, for this pairing",
                        "只接受你自己的 Dot 的一个订阅，仅限当前绑定",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(say("Turn On Dot", "开启 Dot"), Intent::Grant)
        } else {
            Sheet::new(say("Turn off Dot?", "关闭 Dot？"))
                .callout(
                    Tone::Danger,
                    say(
                        "The subscription, the cloud connection and its saved key are removed from this Mac",
                        "将删除本机的订阅、云端连接和保存的密钥",
                    ),
                    say(
                        "Using Dot again needs the setup again.",
                        "再次使用需要重新设置。",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(say("Turn Off and Clear", "关闭并清除"), Intent::Destructive)
        };
        let was_running = self.worker_running();
        if self.review_sheet(sheet) != Answer::Primary {
            // Cancel keeps the running session as it is.
            self.refresh_menu(true);
            return;
        }
        if was_running {
            self.stop_worker();
        }
        let mut r = self.core().desktop.set_dot_events(enable);
        if r.is_ok() && !enable {
            r = self
                .purge_dot_subscription()
                .and_then(|()| self.forget_dot_key(Some(&bot)));
            self.end_dot_session();
        }
        self.report(r);
        if was_running {
            self.start_worker();
        } else {
            self.refresh_menu(true);
        }
    }

    /// Opt-in memory of today's Dot messages for 今日消息 and 追问.
    pub(in crate::desktop::macos) fn toggle_dot_excerpts(&self) {
        let before = self.meta();
        if before.binding.is_none() || !before.dot_events {
            return;
        }
        let enable = !before.dot_excerpts;
        let sheet = if enable {
            Sheet::new(say(
                "Remember today’s Dot replies?",
                "记住今天的 Dot 回复？",
            ))
            .callout(
                Tone::Info,
                say("Kept in memory on this Mac only", "仅保存在本机内存"),
                say(
                    "Up to 20 excerpts for 今日消息 and 追问, cleared at midnight or on stop.",
                    "最多 20 条摘录，供「今日消息」「追问」使用，午夜或停止时清除。",
                ),
            )
            .safe(say("Cancel", "取消"))
            .primary(say("Remember Replies", "开始记住"), Intent::Grant)
        } else {
            Sheet::new(say("Stop remembering Dot replies?", "不再记住 Dot 回复？"))
                .callout(
                    Tone::Danger,
                    say("Excerpts are cleared now", "摘录将立即清空"),
                    say(
                        "今日消息 and 追问 will be empty.",
                        "「今日消息」「追问」将没有内容。",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(say("Turn Off and Clear", "关闭并清空"), Intent::Destructive)
        };
        self.change_access(&before, sheet, |store| store.set_dot_excerpts(enable));
    }

    /// The runtime key and Tunnel ID, typed by the user. The key is
    /// checked, kept in memory, and saved in the Keychain only if chosen.
    pub(in crate::desktop::macos) fn enter_dot_cloud(&self) {
        let meta = self.meta();
        let Some(bot) = meta.binding.as_ref().map(|b| b.bot.clone()) else {
            return;
        };
        if !meta.dot_events {
            return;
        }
        let current = meta.dot_cloud.clone().unwrap_or_default();
        let keep_titles = vec![
            say("Only until wx2gpt quits", "仅本次运行期间").to_owned(),
            say(
                "In this Mac's Keychain (reconnects after a restart)",
                "存入本机钥匙串（重启后自动连接）",
            )
            .to_owned(),
        ];
        let sheet = Sheet::new(say("Connect Dot to this Mac", "把 Dot 连到这台 Mac"))
            .subtitle(say(
                "Paste the key first, while it is still shown. Then go back to the Tunnels tab and copy the Tunnel ID.",
                "先粘贴密钥（它只显示一次），再回到 Tunnels 标签页复制 Tunnel ID。",
            ))
            .field(Field::secure(say("Restricted API key", "受限 API 密钥")))
            .field(Field::text(
                "Tunnel ID",
                current.tunnel.as_deref().unwrap_or_default(),
                80,
                "tunnel_…",
            ))
            .field(Field::choice(
                say("Keep the key", "密钥保存方式"),
                keep_titles,
                usize::from(current.key_saved),
                0,
            ))
            .note(say(
                "Tunnels: Read + Use only, never an admin key. The key goes only to the connection helper inside wx2gpt and is never shown again, logged or written to a file.",
                "只需 Tunnels：Read + Use，不要用管理员密钥。密钥只交给 wx2gpt 内置的连接助手，不会再显示、记录或写入文件。",
            ))
            .safe(say("Cancel", "取消"))
            .primary(say("Connect", "连接"), Intent::Grant);
        let (answer, entered) = self.form(sheet, |v| {
            let key = RuntimeKey::parse(&v[0]).map_err(|p| {
                Invalid::at(
                    0,
                    match p {
                        KeyProblem::Admin => say(
                            "This is an admin key. Create a restricted key with Tunnels Read and Use instead.",
                            "这是管理员密钥。请改为创建只有 Tunnels Read 和 Use 权限的受限密钥。",
                        ),
                        KeyProblem::Incomplete => say(
                            "Paste the whole key. It starts with sk- and is shown once when created.",
                            "请粘贴完整密钥，以 sk- 开头，只在创建时显示一次。",
                        ),
                    },
                )
            })?;
            let tunnel = TunnelId::parse(&v[1]).map_err(|_| {
                Invalid::at(
                    1,
                    say(
                        "Copy the whole Tunnel ID from the Tunnels page. It starts with tunnel_.",
                        "请从 Tunnels 页面完整复制 Tunnel ID，以 tunnel_ 开头。",
                    ),
                )
            })?;
            Ok((tunnel, key, v[2] == "1"))
        });
        let (Answer::Primary, Some((tunnel, key, keep))) = (answer, entered) else {
            return;
        };
        let same_tunnel = current.tunnel.as_deref() == Some(tunnel.as_str());
        if !same_tunnel && !self.confirm_new_dot_target() {
            return;
        }
        let cloud = DotCloud {
            tunnel: Some(tunnel.as_str().to_owned()),
            key_saved: keep,
            plugin_ready: current.plugin_ready && same_tunnel,
        };
        let save = || self.save_dot_cloud(&bot, cloud, &key);
        if same_tunnel {
            let r = save();
            self.report(r);
        } else {
            self.change_dot_target(save);
        }
        if self.dot_key(&self.meta()).is_some() {
            self.core().dot.connector.retry();
        }
        self.refresh_menu(true);
    }

    /// Saves the settings and the key so that a failure leaves neither a
    /// key without settings nor settings that claim a missing key.
    fn save_dot_cloud(
        &self,
        bot: &str,
        cloud: DotCloud,
        key: &RuntimeKey,
    ) -> Result<(), &'static str> {
        let keep = cloud.key_saved;
        if keep {
            TunnelKeychain.set(bot, key.expose())?;
            let saved = self.core().desktop.set_dot_cloud(Some(cloud));
            if let Err(e) = saved {
                let _ = TunnelKeychain.delete(bot);
                return Err(e);
            }
        } else {
            self.core().desktop.set_dot_cloud(Some(cloud))?;
            TunnelKeychain.delete(bot)?;
        }
        self.keep_dot_key(key.clone());
        Ok(())
    }

    /// Asked before Dot moves to another tunnel when a subscription exists:
    /// it ends, and the instructions are needed again.
    fn confirm_new_dot_target(&self) -> bool {
        if !self.dot_subscription_live() {
            // Nothing the user would lose; anything stale is still removed.
            return true;
        }
        let sheet = Sheet::new(say("Connect Dot another way?", "改用别的方式连接 Dot？"))
            .callout(
                Tone::Warning,
                say("The current Dot subscription ends", "当前的 Dot 订阅会结束"),
                say(
                    "WeChat pauses briefly. Paste new instructions into Dot afterwards.",
                    "微信连接会短暂暂停，之后需把新的说明发给 Dot。",
                ),
            )
            .safe(say("Cancel", "取消"))
            .primary(say("Continue", "继续"), Intent::Confirm);
        self.show(sheet) == Answer::Primary
    }

    /// The advanced path for earlier setups: the user runs the tunnel.
    pub(in crate::desktop::macos) fn use_own_tunnel(&self) {
        let meta = self.meta();
        let Some(bot) = meta.binding.as_ref().map(|b| b.bot.clone()) else {
            return;
        };
        if !meta.dot_events {
            return;
        }
        if meta
            .dot_cloud
            .as_ref()
            .is_some_and(|c| c.helper_tunnel().is_none())
        {
            // Already on an own tunnel: just the command it runs.
            let sheet = Sheet::new(say("Your own tunnel", "你自己的 Tunnel"))
                .exact(say("Server command", "服务器命令"), server_command())
                .primary(say("OK", "好"), Intent::Confirm);
            self.show(sheet);
            return;
        }
        let sheet = Sheet::new(say("Use your own tunnel?", "使用你自己的 Tunnel？"))
            .subtitle(say(
                "For setups that already run tunnel-client themselves. No new key is needed.",
                "适用于已经自行运行 tunnel-client 的设置，不需要新的密钥。",
            ))
            .exact(say("Server command", "服务器命令"), server_command())
            .note(say(
                "wx2gpt does not start or check your tunnel. Any key saved here is removed.",
                "wx2gpt 不会启动或检查你的 Tunnel，这里保存的密钥会被删除。",
            ))
            .safe(say("Cancel", "取消"))
            .primary(
                say("Use My Own Tunnel", "使用自己的 Tunnel"),
                Intent::Confirm,
            );
        if self.show(sheet) != Answer::Primary || !self.confirm_new_dot_target() {
            return;
        }
        self.change_dot_target(|| {
            self.forget_dot_key(Some(&bot))?;
            self.core().desktop.set_dot_cloud(Some(DotCloud::default()))
        });
    }

    /// The user says the plugin is added and on; wx2gpt cannot see it.
    pub(in crate::desktop::macos) fn confirm_dot_plugin(&self) {
        let meta = self.meta();
        let Some(cloud) = meta.dot_cloud.clone() else {
            return;
        };
        let sheet = Sheet::new(say("Is the wx2gpt plugin on?", "wx2gpt 插件已开启了吗？"))
            .callout(
                Tone::Info,
                say(
                    "The plugin lets Dot reach this Mac through your tunnel",
                    "插件让 Dot 通过你的 Tunnel 连到这台 Mac",
                ),
                say(
                    "wx2gpt can't see your ChatGPT account, so confirm only after every step below. Some accounts need Work Cloud for this.",
                    "wx2gpt 看不到你的 ChatGPT 账号，请完成下面每一步后再确认。部分账号需要 Work Cloud 才能使用。",
                ),
            )
            .fact(
                "1",
                say(
                    "ChatGPT Plugins: + › Add custom MCP server",
                    "ChatGPT 插件页：+ › Add custom MCP server",
                ),
            )
            .fact(
                "2",
                say(
                    "Connection: Tunnel, then choose your wx2gpt tunnel",
                    "Connection 选 Tunnel，再选你的 wx2gpt Tunnel",
                ),
            )
            .fact("3", say("Create as a plugin", "选 Create as a plugin"))
            .fact(
                "4",
                say(
                    "In the cloud Dot conversation you'll use, turn the plugin on",
                    "在要用的云端 Dot 对话里开启这个插件",
                ),
            )
            .safe(say("Not Yet", "还没有"))
            .primary(say("Yes, It's On", "已开启"), Intent::Confirm);
        if self.show(sheet) != Answer::Primary {
            return;
        }
        let r = self.core().desktop.set_dot_cloud(Some(DotCloud {
            plugin_ready: true,
            ..cloud
        }));
        self.report(r);
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn retry_dot_cloud(&self) {
        let mut core = self.core_mut();
        // A saved key is read again, in case it was missing before.
        if core.dot.key.is_none() {
            core.dot.looked_up = None;
        }
        core.dot.connector.retry();
        drop(core);
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn disconnect_dot_cloud(&self) {
        let meta = self.meta();
        if meta.dot_cloud.is_none() {
            return;
        }
        let sheet = Sheet::new(say("Disconnect Dot's cloud access?", "断开 Dot 的云端连接？"))
            .callout(
                Tone::Danger,
                say(
                    "The connection helper stops and the key saved on this Mac is removed",
                    "连接助手会停止，本机保存的密钥会被删除",
                ),
                say(
                    "The Dot subscription ends too. Your Tunnel and key on the OpenAI Platform stay; delete them there if you no longer need them.",
                    "Dot 订阅也会结束。OpenAI Platform 上的 Tunnel 和密钥仍然存在，不再需要时请在那里删除。",
                ),
            )
            .safe(say("Cancel", "取消"))
            .primary(say("Disconnect", "断开"), Intent::Destructive);
        if self.show(sheet) != Answer::Primary {
            return;
        }
        let bot = meta.binding.as_ref().map(|b| b.bot.as_str());
        self.change_dot_target(|| {
            self.forget_dot_key(bot)?;
            self.core().desktop.set_dot_cloud(None)
        });
        self.core_mut().dot.opened = Default::default();
    }

    /// One complete message for the user's Dot conversation, with a fresh
    /// one-time code. Only its digest reaches the worker; the text exists
    /// while the sheet is open and, if the user copies it, briefly on the
    /// clipboard.
    pub(in crate::desktop::macos) fn show_dot_code(&self) {
        let meta = self.meta();
        if !matches!(next(&self.dot_facts(&meta)), Step::Subscribe { .. }) {
            self.refresh_menu(true);
            return;
        }
        if !self.worker_running() {
            self.inform(
                Tone::Info,
                say("Start wx2gpt first", "请先开始连接"),
                say(
                    "The running connection checks the code.",
                    "激活码需由运行中的连接验证。",
                ),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        let Some((code, text)) = platform::turn_code()
            .ok()
            .and_then(|code| instructions(&code, english()).map(|t| (code, t)))
        else {
            self.inform(
                Tone::Warning,
                say("No instructions were created", "没有生成说明"),
                say("This Mac could not create a code.", "本机无法生成激活码。"),
                say("Try again in a moment.", "请稍后重试。"),
            );
            return;
        };
        let expires = platform::now_ms() + ACTIVATION_MS;
        let sent = self.core_mut().worker.as_mut().is_some_and(|w| {
            w.is_running() && w.send_activation(&events::activation_digest(&code), expires)
        });
        drop(code);
        if !sent {
            self.inform(
                Tone::Warning,
                say("The code could not be used", "激活码无法使用"),
                say("The connection stopped first.", "连接已先停止。"),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        self.core_mut().dot.code_shown();
        let sheet = Sheet::new(say(
            "Instructions for your Dot conversation",
            "发给 Dot 对话的说明",
        ))
        .subtitle(say(
            "Paste this into your Dot conversation in the cloud, with the wx2gpt plugin on. Not into WeChat or a local Codex project.",
            "粘贴到云端的 Dot 对话里，并确认 wx2gpt 插件已开启。不要发到微信或本地 Codex 项目。",
        ))
        .exact(say("Instructions", "说明"), text.clone())
        .fact(
            say("Valid", "有效期"),
            say(
                "Once, for 10 minutes. New instructions cancel these.",
                "只能用一次，10 分钟内有效。重新生成后旧的失效。",
            ),
        )
        .note(say(
            "Nothing is sent for you. A copy leaves the clipboard after 2 minutes unless you copied something else.",
            "不会替你发送。拷贝后 2 分钟内若没有拷贝其他内容，会自动从剪贴板移除。",
        ))
        .safe(say("Close", "关闭"))
        .primary(say("Copy Instructions", "拷贝说明"), Intent::Confirm);
        if self.show(sheet) == Answer::Primary {
            self.copy_instructions(&text);
        }
        self.refresh_menu(true);
    }

    /// Copies the instructions while their code still works.
    fn copy_instructions(&self, text: &str) {
        let live = self.core().dot.code_minutes_left().is_some()
            && self
                .core()
                .worker
                .as_ref()
                .is_some_and(|w| w.dot().state != DotState::Verified);
        if !live {
            self.inform(
                Tone::Info,
                say("Not copied", "没有拷贝"),
                say(
                    "These instructions are no longer valid.",
                    "这份说明已失效。",
                ),
                say("Create new instructions.", "请重新生成说明。"),
            );
            return;
        }
        if !self.core_mut().dot.clip.copy(text) {
            self.inform(
                Tone::Warning,
                say("Not copied", "没有拷贝"),
                say(
                    "The clipboard didn't accept it.",
                    "剪贴板没有接受这段内容。",
                ),
                say(
                    "Create new instructions and select the text to copy it yourself.",
                    "请重新生成说明，并自行选中文字拷贝。",
                ),
            );
        }
    }

    /// Test Connection: one fixed request through the live subscription;
    /// the page shows the agent's correlated answer, or that none came.
    pub(in crate::desktop::macos) fn test_dot(&self) {
        let verified = self
            .core()
            .worker
            .as_ref()
            .is_some_and(|w| w.dot().state == DotState::Verified);
        if !verified {
            self.refresh_menu(true);
            return;
        }
        let sent = self
            .core_mut()
            .worker
            .as_mut()
            .is_some_and(|w| w.is_running() && w.send_probe());
        if !sent {
            self.inform(
                Tone::Info,
                say("Start wx2gpt first", "请先开始连接"),
                say(
                    "The running connection sends the test.",
                    "测试由运行中的连接发送。",
                ),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        self.core_mut().dot.auto_tested = true;
        self.refresh_menu(true);
    }
}
