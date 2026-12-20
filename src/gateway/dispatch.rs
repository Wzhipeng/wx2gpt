//! Route selection, owner commands and per-route admission.

use std::sync::Arc;
use std::thread;

use crate::gateway::commands::{self, Command};
use crate::gateway::config::RouteMode;
use crate::platform::{self, lock};
use crate::wechat::{self, Inbound};

use super::phone::{self, Stamp, Target};
use super::{BusyGuard, Gateway, RouteSlot};

impl Gateway {
    pub(super) fn dispatch(self: &Arc<Self>, message: Inbound) {
        println!("INBOUND");
        if !wechat::fresh(message.create_ms, platform::now_ms(), 0) {
            // A slow send or sleep may have aged messages already in the queue.
            lock(&self.phone).reset();
            return;
        }
        let context = message.context;
        if message.oversize {
            lock(&self.phone).reset();
            self.say(
                &context,
                &format!(
                    "Message too long; the limit is {} bytes.",
                    wechat::MAX_INBOUND_TEXT
                ),
            );
            return;
        }
        let command = commands::parse(&message.text);
        // Never carry a previous target's permissions through a failed switch.
        if matches!(
            command,
            Command::Use(_) | Command::Leave | Command::Usage(_) | Command::Unknown
        ) {
            lock(&self.phone).reset();
        }
        match command {
            Command::Plain => {
                let text = message.text.trim();
                if let Some(word) = phone::word(text) {
                    self.handle_word(word, context);
                } else if !self.handle_form(text, &context) {
                    self.send_plain(text.to_owned(), context);
                }
            }
            Command::Menu => self.show_root_menu(&context),
            Command::Say(text) => {
                lock(&self.phone).cancel_inputs();
                self.send_plain(text, context);
            }
            Command::Use(alias) => {
                if self.project(&alias).is_some() {
                    self.open_project(&alias, context);
                } else {
                    self.select_route(&alias, &context);
                }
            }
            Command::Leave => {
                let msg = match &self.default_alias {
                    Some(d) => format!(
                        "{} [{}]",
                        self.t(
                            "已清除选择。纯文本发送到",
                            "Selection cleared. Plain text goes to"
                        ),
                        self.target_label(&Target::Route(d.clone()))
                    ),
                    None => "Selection cleared. Plain text is not forwarded.".to_owned(),
                };
                self.say(&context, &msg);
            }
            Command::Unknown => self.say(
                &context,
                self.t(
                    "未知指令。发送 /help 或 菜单。",
                    "Unknown command. Send /help.",
                ),
            ),
            Command::Usage(u) => self.say(&context, u),
            Command::Help => {
                let mut text = self.t(commands::HELP_ZH, commands::HELP).to_owned();
                if self.dot.is_some() || self.events.is_some() {
                    text.push('\n');
                    text.push_str(self.t(commands::DOT_HELP_ZH, commands::DOT_HELP));
                }
                self.say(&context, &text);
            }
            Command::Routes => self.say(&context, &self.routes_text()),
            Command::Status(None) => {
                let mut lines = vec![self.status_text()];
                lines.extend(self.routes.iter().map(|s| status_line(s)));
                lines.extend(
                    self.projects
                        .iter()
                        .map(|p| format!("{}: project {}", p.alias, p.name)),
                );
                self.say(&context, &lines.join("\n"));
            }
            Command::Status(Some(alias)) => match (self.slot(&alias), self.project(&alias)) {
                (Some(s), _) => self.say(&context, &status_line(&s)),
                (None, Some(p)) => self.say(
                    &context,
                    &format!(
                        "{}: project {}. {}",
                        p.alias,
                        p.name,
                        self.t("发送 菜单 选择会话。", "Send menu to pick a conversation.")
                    ),
                ),
                _ => self.say(
                    &context,
                    self.t(
                        "未知的别名。发送 /projects 查看。",
                        "Unknown alias. Send /routes.",
                    ),
                ),
            },
            Command::Ask { alias, text } => match (self.slot(&alias), self.project(&alias)) {
                (Some(s), _) => self.ask(s, text, context),
                (None, Some(_)) => self.say(
                    &context,
                    &format!(
                        "{} /use {alias}",
                        self.t(
                            "项目需要先选择会话。发送 菜单 或",
                            "Pick a conversation in this project first. Send menu or"
                        )
                    ),
                ),
                _ => self.say(
                    &context,
                    self.t(
                        "未知的别名。发送 /projects 查看。",
                        "Unknown alias. Send /routes.",
                    ),
                ),
            },
            Command::Steer { alias, code, text } => {
                self.control(&alias, &code, Some(text), context)
            }
            Command::Stop { alias, code } => self.control(&alias, &code, None, context),
            Command::Dot(text) => self.dot_request(text, context),
        }
    }

    /// Ordinary text goes to the confirmed selection or the default route only.
    fn send_plain(self: &Arc<Self>, text: String, context: String) {
        let now = Stamp::now();
        let target = {
            let mut phone = lock(&self.phone);
            if phone.loading {
                drop(phone);
                self.say(
                    &context,
                    self.t(
                        "列表正在加载，这条消息没有发送。请稍后再选。",
                        "A list is loading; this message was not sent. Choose again shortly.",
                    ),
                );
                return;
            }
            phone.plain_target(self.default_alias.as_deref(), now)
        };
        match target {
            Some(Target::Route(alias)) => match self.slot(&alias) {
                Some(s) => {
                    lock(&self.phone).touch(&Target::Route(alias), now);
                    self.ask(s, text, context);
                }
                None => {
                    lock(&self.phone).reset();
                    self.say(
                        &context,
                        self.t(
                            "该会话已不可用，已清除选择。",
                            "That route is no longer available. Selection cleared.",
                        ),
                    );
                }
            },
            Some(Target::Thread(t)) => {
                if self.project(&t.project).is_none() {
                    lock(&self.phone).reset();
                    self.say(
                        &context,
                        self.t(
                            "项目授权已撤销，已清除选择。",
                            "The project grant was revoked. Selection cleared.",
                        ),
                    );
                    return;
                }
                lock(&self.phone).touch(&Target::Thread(t.clone()), now);
                let gateway = self.clone();
                thread::spawn(move || {
                    let outcome = gateway.run_project_thread(&t, &text, &context);
                    gateway.say(&context, &format!("{} {outcome}", gateway.thread_label(&t)));
                });
            }
            None => self.say(
                &context,
                self.t(
                    "没有选择会话。发送 菜单，或 /ask 别名 内容。",
                    "No route selected. Use /use ALIAS or /ask ALIAS TEXT; send /help.",
                ),
            ),
        }
    }

    fn routes_text(&self) -> String {
        if self.routes.is_empty()
            && self.projects.is_empty()
            && self.dot.is_none()
            && self.events.is_none()
        {
            return self.t("没有配置任何会话。", "No routes configured.").into();
        }
        let mut out = self.t("可用：", "Routes:").to_owned();
        if let Some(default) = self.default_alias.as_deref() {
            let active = lock(&self.phone).plain_target(Some(default), Stamp::now());
            if let Some(target) = active {
                out.push_str(&format!(
                    "\n{} [{}]",
                    self.t("纯文本发送到", "Plain text goes to"),
                    self.target_label(&target)
                ));
            }
            out.push_str(self.t(
                "\n发送 菜单 浏览，或 /use 别名 选择（15 分钟）。",
                "\nSend menu to browse, or /use ALIAS to select for 15 minutes.",
            ));
        }
        let mode = |text: bool| {
            if text {
                self.t("文字回复", "text replies")
            } else {
                self.t("仅状态", "status only")
            }
        };
        for s in &self.routes {
            let kind = match s.config.mode {
                RouteMode::Managed => self.t("只读聊天", "managed, read-only"),
                RouteMode::Existing => self.t("已有会话", "existing conversation"),
            };
            out.push_str(&format!(
                "\n- {} ({kind}, {})",
                s.config.alias,
                mode(s.config.allow_text_reply)
            ));
        }
        for p in &self.projects {
            out.push_str(&format!(
                "\n- {} ({} {}, {})",
                p.alias,
                self.t("项目", "project"),
                p.name,
                mode(p.allow_text_reply)
            ));
        }
        if self.dot.is_some() || self.events.is_some() {
            out.push_str(self.t("\n- /dot 已开启", "\n- /dot is enabled"));
        }
        out
    }

    fn ask(self: &Arc<Self>, slot: Arc<RouteSlot>, text: String, context: String) {
        {
            let mut runtime = lock(&slot.runtime);
            if runtime.busy {
                drop(runtime);
                self.say(
                    &context,
                    &format!(
                        "[{}] {}",
                        slot.config.alias,
                        self.t(
                            "正在处理上一条请求，请稍后再发。",
                            "busy with a pending request; try later."
                        )
                    ),
                );
                return;
            }
            runtime.busy = true;
        }
        let gateway = self.clone();
        thread::spawn(move || {
            let _guard = BusyGuard(slot.clone());
            let outcome = match slot.config.mode {
                RouteMode::Existing => gateway.run_existing(&slot, &text, &context),
                RouteMode::Managed => gateway.run_managed(&slot, &text, &context),
            };
            gateway.say(&context, &format!("[{}] {outcome}", slot.config.alias));
        });
    }

    pub(super) fn dot_request(self: &Arc<Self>, text: String, context: String) {
        if let Some(events) = &self.events {
            if !events.connected() {
                self.say(
                    &context,
                    self.t(
                        "[dot] Dot 尚未连接。请在 Mac 的 wx2gpt「Dot」页完成订阅验证。",
                        "[dot] Dot is not connected. Finish the subscription check on the Dot page of wx2gpt on the Mac.",
                    ),
                );
                return;
            }
            let events = events.clone();
            let gateway = self.clone();
            thread::spawn(move || {
                let msg = match events.submit(&text, &context) {
                    Ok(()) => gateway
                        .t(
                            "[dot] 已发送给 Dot，回复会发到这里（10 分钟内有效）。",
                            "[dot] sent to Dot. The reply comes here (valid for 10 minutes).",
                        )
                        .to_owned(),
                    Err(e) => format!("[dot] {e}"),
                };
                gateway.say(&context, &msg);
            });
            return;
        }
        let Some(hub) = &self.dot else {
            self.say(&context, self.t(
                "[dot] Dot 未开启。可在 Mac 的 wx2gpt「Dot」页开启。发送 菜单 查看可用会话。",
                "[dot] No local agent connected. Cloud Dot is not connected through wx2gpt. Send /projects for available conversations.",
            ));
            return;
        };
        match hub.enqueue(text, context.clone(), platform::now_ms()) {
            Ok(_) => self.say(
                &context,
                "[dot] queued for the local Dot agent; expires in 10 minutes.",
            ),
            Err(e) => self.say(&context, &format!("[dot] {e}")),
        }
    }

    pub(super) fn sweep_dot(&self) {
        let mut expired = Vec::new();
        if let Some(hub) = &self.dot {
            expired.extend(hub.expire(platform::now_ms()));
        }
        if let Some(events) = &self.events {
            expired.extend(events.expire());
        }
        for context in expired {
            self.say(
                &context,
                self.t(
                    "[dot] 已过期，未收到回复。",
                    "[dot] expired without a reply.",
                ),
            );
        }
    }
}

fn status_line(slot: &RouteSlot) -> String {
    let runtime = lock(&slot.runtime);
    let alias = &slot.config.alias;
    match slot.config.mode {
        // The bridge cannot see what the desktop conversation is doing.
        RouteMode::Existing => {
            let bridge = if runtime.busy {
                "pending request"
            } else {
                "available"
            };
            format!("{alias}: existing, bridge {bridge}; desktop activity unknown")
        }
        RouteMode::Managed => {
            let state = match (&runtime.active, runtime.busy) {
                (Some(a), _) => format!("running turn {}", a.code),
                (None, true) => "starting".to_owned(),
                (None, false) => "idle".to_owned(),
            };
            let session = if runtime
                .session
                .as_ref()
                .is_some_and(|s| !s.connection.is_closed())
            {
                "session live"
            } else {
                "no session"
            };
            format!("{alias}: managed, {session}, {state}")
        }
    }
}
