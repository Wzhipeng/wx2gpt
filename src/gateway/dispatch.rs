//! Route selection, owner commands and per-route admission.

use std::sync::Arc;
use std::thread;

use crate::gateway::commands::{self, Command};
use crate::gateway::config::RouteMode;
use crate::platform::{self, lock};
use crate::wechat::{self, Inbound};

use super::phone::{self, Plain, Stamp, Target};
use super::{BusyGuard, Gateway, RouteSlot, WorkGuard};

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
                let mut text = commands::help(
                    self.t(commands::HELP_ZH, commands::HELP),
                    self.timing().idle_minutes,
                );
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
            phone.plain(self.default_alias.as_deref(), now)
        };
        match target {
            Plain::Target(target) => self.send_to(target, text, context),
            Plain::Expired(ended) => {
                if self
                    .default_alias
                    .as_ref()
                    .is_some_and(|d| matches!(&ended.target, Target::Route(a) if a == d))
                {
                    // Same destination either way.
                    return self.send_to(ended.target, text, context);
                }
                self.expired_selection(ended, context);
            }
            Plain::None => self.say(
                &context,
                self.t(
                    "没有选择会话。发送 菜单，或 /ask 别名 内容。",
                    "No route selected. Use /use ALIAS or /ask ALIAS TEXT; send /help.",
                ),
            ),
        }
    }

    fn send_to(self: &Arc<Self>, target: Target, text: String, context: String) {
        match target {
            Target::Route(alias) => match self.slot(&alias) {
                Some(s) => self.ask(s, text, context),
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
            Target::Thread(t) => {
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
                let gateway = self.clone();
                let work = WorkGuard::begin(self, t.thread_id.clone());
                thread::spawn(move || {
                    let outcome = gateway.run_project_thread(&t, &text, &context, &work);
                    gateway.say(&context, &format!("{} {outcome}", gateway.thread_label(&t)));
                });
            }
        }
    }

    /// The selection ended after its idle time. The text is never sent. If
    /// the conversation was provably still busy at the idle deadline (a turn
    /// that started no later than the deadline and was running then), the
    /// selection is offered back after fresh permission checks, once the
    /// notice is confirmed delivered and nothing changed meanwhile. The user
    /// sends again explicitly.
    fn expired_selection(self: &Arc<Self>, ended: phone::Ended, context: String) {
        let minutes = ended.ttl.as_secs() / 60;
        let label = self.target_label(&ended.target);
        let has_safe = self.default_alias.is_some();
        let refused = match (self.lang, has_safe) {
            (super::PhoneLanguage::Chinese, true) => format!(
                "[{label}] 选择已结束（空闲上限 {minutes} 分钟）；这条消息没有发送。重新发送将发往安全聊天，或发送 菜单 重新选择。"
            ),
            (super::PhoneLanguage::Chinese, false) => format!(
                "[{label}] 选择已结束（空闲上限 {minutes} 分钟）；这条消息没有发送。请用 /use 别名 重新选择，或 /ask 别名 内容。"
            ),
            (super::PhoneLanguage::English, true) => format!(
                "[{label}] The selection ended (idle limit {minutes} min); this message was not sent. Sending again goes to the safe chat, or send menu to choose."
            ),
            (super::PhoneLanguage::English, false) => format!(
                "[{label}] The selection ended (idle limit {minutes} min); this message was not sent. Use /use ALIAS to select again, or /ask ALIAS TEXT."
            ),
        };
        let slot = match &ended.target {
            Target::Route(alias) => match self.slot(alias) {
                Some(s) if s.config.thread_id.is_some() => Some(s),
                _ => return self.say(&context, &refused),
            },
            Target::Thread(_) => None,
        };
        let Some(deadline) = ended.deadline else {
            return self.say(&context, &refused);
        };
        if self.loading.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return self.say(&context, &refused);
        }
        let epoch = lock(&self.phone).begin_load();
        let gateway = self.clone();
        thread::spawn(move || {
            let _loading = super::phone::LoadingGuard(&gateway);
            let turns = match (&ended.target, &slot) {
                (Target::Thread(t), _) => gateway.verified_thread_turns(t),
                (Target::Route(_), Some(slot)) => gateway.verified_route_turns(slot),
                _ => None,
            };
            let now = Stamp::now();
            let resume = turns
                .as_ref()
                .and_then(crate::codex::turn_times)
                .zip(now.unix_secs())
                .and_then(|(times, unix_now)| {
                    super::timing::covered_deadline(&times, deadline, ended.ttl.as_secs(), unix_now)
                        .map(|since| now.ago(unix_now.saturating_sub(since)))
                });
            if !lock(&gateway.phone).end_load(epoch) {
                return gateway.say(&context, &refused);
            }
            let Some(since) = resume else {
                return gateway.say(&context, &refused);
            };
            let notice = match gateway.lang {
                super::PhoneLanguage::Chinese => format!(
                    "[{label}] 这条消息没有发送。Codex 显示该会话在空闲期限到达时仍在运行，选择已保留；请重新发送。"
                ),
                super::PhoneLanguage::English => format!(
                    "[{label}] This message was not sent. Codex shows this conversation was still running at the idle limit, so the selection continues; please send it again."
                ),
            };
            if gateway.reply(&context, &notice) == crate::wechat::Delivery::Confirmed {
                let mut phone = lock(&gateway.phone);
                if phone.epoch == epoch && phone.selection.is_none() {
                    phone.select(ended.target, ended.key, since, ended.ttl);
                }
            }
        });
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
            out.push_str(&match self.lang {
                super::PhoneLanguage::Chinese => format!(
                    "\n发送 菜单 浏览，或 /use 别名 选择（空闲 {} 分钟后结束）。",
                    self.timing().idle_minutes
                ),
                super::PhoneLanguage::English => format!(
                    "\nSend menu to browse, or /use ALIAS to select (ends after {} min without activity).",
                    self.timing().idle_minutes
                ),
            });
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
        let work = WorkGuard::begin(
            self,
            self.work_key(&Target::Route(slot.config.alias.clone())),
        );
        thread::spawn(move || {
            let _guard = BusyGuard(slot.clone());
            let outcome = match slot.config.mode {
                RouteMode::Existing => gateway.run_existing(&slot, &text, &context, &work),
                RouteMode::Managed => gateway.run_managed(&slot, &text, &context, &work),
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
