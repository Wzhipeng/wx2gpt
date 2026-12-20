//! Numbered phone menus, reserved words and pending inputs.
//!
//! A menu lists only what this owner enabled. Numbers are interpreted only
//! against the latest menu that WeChat confirmed as delivered, within the
//! menu timeout it was sent with. Every navigation step disarms the previous write destination.
//! Ordinary text never navigates; navigation never runs a prompt.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use crate::codex::projects::clean_title;
use crate::gateway::config::RouteMode;
use crate::platform::lock;
use crate::wechat::Delivery;

use crate::gateway::phone::{
    ChoiceError, Form, FormInput, Idle, Item, ProjectList, Stamp, Target, ThreadRef, Word,
};
use crate::gateway::Gateway;

/// Clears the background-load flag however the loader ends.
pub(in crate::gateway) struct LoadingGuard<'a>(pub(in crate::gateway) &'a Gateway);

impl Drop for LoadingGuard<'_> {
    fn drop(&mut self) {
        self.0.loading.store(false, Ordering::SeqCst);
    }
}

impl Gateway {
    fn route_label(&self, alias: &str) -> String {
        if self.default_alias.as_deref() == Some(alias) {
            self.t("安全聊天（只读）", "safe chat (read-only)")
                .to_owned()
        } else {
            alias.to_owned()
        }
    }

    pub(in crate::gateway) fn target_label(&self, target: &Target) -> String {
        match target {
            Target::Route(alias) => self.route_label(alias),
            Target::Thread(t) => format!("{} · {}", t.project, t.title),
        }
    }

    /// Where plain text goes with nothing selected.
    fn plain_hint(&self) -> &'static str {
        if self.default_alias.is_some() {
            self.lang.pick(
                "纯文本发送到只读的安全聊天。",
                "Plain text goes to the read-only safe chat.",
            )
        } else {
            self.lang.pick(
                "纯文本不会转发；请用 /use 或 /ask。",
                "Plain text is not forwarded; use /use or /ask.",
            )
        }
    }

    pub(in crate::gateway) fn status_only_note(&self) -> &'static str {
        self.lang.pick(
            "仅状态：任务仍会执行，但不会把回答文字发回微信。如需回答，请在 Mac 的 wx2gpt 中为它开启「过滤后的文字回复」。",
            "Status only: the task still runs, but no answer text is sent back. To receive answers, enable filtered text replies for it in wx2gpt on the Mac.",
        )
    }

    /// Sends a menu and makes its numbers usable only after confirmed delivery.
    fn deliver_menu(&self, context: &str, text: &str, epoch: u64) {
        if self.reply(context, text) == Delivery::Confirmed {
            lock(&self.phone).mark_delivered(epoch);
        }
    }

    /// Sends an input prompt. The input is armed only after confirmed delivery.
    fn prompt(&self, form: Form, text: &str, context: &str) {
        let timing = self.timing();
        let epoch = lock(&self.phone).offer_form(form, Stamp::now(), &timing);
        self.deliver_menu(context, text, epoch);
    }

    /// The root menu. Opening it disarms any earlier selection.
    pub(in crate::gateway) fn show_root_menu(&self, context: &str) {
        let mut items = Vec::new();
        let mut lines = Vec::new();
        let mut add = |item: Item, label: String| {
            let n = items.len() + 1;
            lines.push(format!("{n} {label}"));
            items.push((n, item));
        };
        if let Some(d) = &self.default_alias {
            add(
                Item::Route(d.clone()),
                self.t(
                    "安全聊天（只读、无工具）",
                    "Safe chat (read-only, no tools)",
                )
                .to_owned(),
            );
        }
        for p in &self.projects {
            let name = if p.name.is_empty() { &p.alias } else { &p.name };
            add(
                Item::Project(p.alias.clone()),
                format!("{} {} · {name}", self.t("项目", "Project"), p.alias),
            );
        }
        for s in &self.routes {
            if self.default_alias.as_deref() == Some(s.config.alias.as_str()) {
                continue;
            }
            let kind = match s.config.mode {
                RouteMode::Existing => self.t("会话", "Conversation"),
                RouteMode::Managed => self.t("只读聊天", "Read-only chat"),
            };
            add(
                Item::Route(s.config.alias.clone()),
                format!("{kind} {}", s.config.alias),
            );
        }
        if self.dot.is_some() || self.events.is_some() {
            add(Item::Dot, "Dot".to_owned());
        }
        let current = match &self.default_alias {
            Some(d) => self.route_label(d),
            None => self.t("未选择", "nothing selected").to_owned(),
        };
        let timing = self.timing();
        let text = format!(
            "{} · {}{current}\n{}\n{}",
            self.t("wx2gpt 菜单", "wx2gpt menu"),
            self.t("纯文本：", "Plain text: "),
            lines.join("\n"),
            match self.lang {
                crate::gateway::PhoneLanguage::Chinese => format!(
                    "回复数字选择 · 状态 · 退出（{} 分钟内有效）",
                    timing.menu_minutes
                ),
                crate::gateway::PhoneLanguage::English => format!(
                    "Reply with a number · status · exit (valid for {} min)",
                    timing.menu_minutes
                ),
            }
        );
        let epoch = {
            let mut phone = lock(&self.phone);
            phone.reset();
            phone.offer_menu(items, None, Stamp::now(), timing.menu())
        };
        self.deliver_menu(context, &text, epoch);
    }

    fn project_page_text(&self, list: &ProjectList, items: &[(usize, Item)]) -> Option<String> {
        let p = self.project(&list.project)?;
        let name = if p.name.is_empty() { &p.alias } else { &p.name };
        let mut text = format!(
            "{} {} · {name}（{}/{}）",
            self.t("项目", "Project"),
            p.alias,
            list.page + 1,
            list.pages()
        );
        if items.is_empty() {
            text.push('\n');
            text.push_str(self.t("暂无会话。", "No conversations yet."));
        }
        for (n, item) in items {
            if let Item::Thread(t) = item {
                text.push_str(&format!("\n{n} {}", t.title));
            }
        }
        text.push('\n');
        text.push_str(if list.page + 1 < list.pages() {
            self.t(
                "回复数字选择 · 下一页 · 新建 · 返回 · 退出",
                "Reply with a number · next · new · back · exit",
            )
        } else {
            self.t(
                "回复数字选择 · 新建 · 返回 · 退出",
                "Reply with a number · new · back · exit",
            )
        });
        Some(text)
    }

    /// Shows one page of a snapshot, atomically only if nothing changed since `epoch`.
    fn show_project_page(&self, list: ProjectList, context: &str, epoch: u64) {
        let items = list.page_items();
        let Some(text) = self.project_page_text(&list, &items) else {
            lock(&self.phone).reset();
            self.say(
                context,
                self.t("项目授权已撤销。", "The project grant was revoked."),
            );
            return;
        };
        let ttl = self.timing().menu();
        let offered = lock(&self.phone).offer_menu_if(epoch, items, Some(list), Stamp::now(), ttl);
        if let Some(menu_epoch) = offered {
            self.deliver_menu(context, &text, menu_epoch);
        }
    }

    /// Lists a project's conversations in the background. Plain text is
    /// refused meanwhile, and the result is shown only if the user has not
    /// moved on.
    pub(in crate::gateway) fn open_project(self: &Arc<Self>, alias: &str, context: String) {
        let Some(p) = self.project(alias).cloned() else {
            lock(&self.phone).reset();
            self.say(&context, self.t("未知的项目。", "Unknown project."));
            return;
        };
        if self.loading.swap(true, Ordering::SeqCst) {
            self.say(
                &context,
                self.t(
                    "正在加载，请稍候；消息未发送。",
                    "Still loading; please wait. Nothing was sent.",
                ),
            );
            return;
        }
        let epoch = lock(&self.phone).begin_load();
        let gateway = self.clone();
        thread::spawn(move || {
            let _loading = LoadingGuard(&gateway);
            let result = gateway.load_project_threads(&p);
            match result {
                Ok(threads) => gateway.show_project_page(
                    ProjectList {
                        project: p.alias.clone(),
                        threads,
                        page: 0,
                        page_size: gateway.timing().page(),
                    },
                    &context,
                    epoch,
                ),
                Err(msg) => {
                    if lock(&gateway.phone).end_load(epoch) {
                        gateway.say(&context, &format!("[{}] {msg}", p.alias));
                    }
                }
            }
        });
    }

    fn reply_mode_line(&self, allow_text_reply: bool) -> &'static str {
        if allow_text_reply {
            self.lang
                .pick("回复：过滤后的文字", "Replies: filtered text")
        } else {
            self.status_only_note()
        }
    }

    fn describe_thread(&self, t: &ThreadRef) -> Option<String> {
        let p = self.project(&t.project)?;
        Some(format!(
            "{} [{}]\n{}\n{}\n{}",
            self.t("已选择", "Selected"),
            self.target_label(&Target::Thread(t.clone())),
            self.t(
                "该会话沿用其在 Codex 中的原有权限，可能包括工具和写文件。",
                "This conversation keeps its ORIGINAL Codex permissions, which may include tools and file writes."
            ),
            self.reply_mode_line(self.thread_text_allowed(p, &t.thread_id)),
            match self.lang {
                crate::gateway::PhoneLanguage::Chinese => format!(
                    "纯文本发到这里，空闲 {} 分钟后结束（处理中不计）。改名 · 新建 · 返回 · 退出",
                    self.timing().idle_minutes
                ),
                crate::gateway::PhoneLanguage::English => format!(
                    "Plain text goes here until it has been idle for {} min (time while it works does not count). rename · new · back · exit",
                    self.timing().idle_minutes
                ),
            }
        ))
    }

    /// Selects a target after the confirmation text was delivered.
    fn select_after_notice(&self, target: Target, notice: &str, context: &str) {
        let epoch = {
            let mut phone = lock(&self.phone);
            phone.reset();
            phone.epoch
        };
        if self.reply(context, notice) == Delivery::Confirmed {
            let key = self.work_key(&target);
            let idle = self.timing().idle();
            let mut phone = lock(&self.phone);
            if phone.epoch == epoch {
                phone.select(target, key, Stamp::now(), idle);
            }
        }
    }

    pub(in crate::gateway) fn select_route(&self, alias: &str, context: &str) {
        let Some(slot) = self.slot(alias) else {
            lock(&self.phone).reset();
            self.say(
                context,
                self.t(
                    "未知的别名，已清除选择。",
                    "Unknown alias. Selection cleared.",
                ),
            );
            return;
        };
        let warning = match slot.config.mode {
            RouteMode::Existing => format!(
                "{}\n{}",
                self.t(
                    "这是已有的 Codex 会话，会沿用其原有的工具和写文件权限。",
                    "This is an existing Codex conversation: it runs with its ORIGINAL tool and write permissions.",
                ),
                self.reply_mode_line(slot.config.allow_text_reply)
            ),
            RouteMode::Managed => self
                .t("这是只读聊天，没有工具。", "This is a managed read-only route.")
                .to_owned(),
        };
        let notice = format!(
            "{} [{alias}]\n{warning}\n{}",
            self.t("纯文本将发送到", "Plain text now goes to"),
            self.idle_line()
        );
        self.select_after_notice(Target::Route(alias.to_owned()), &notice, context);
    }

    fn choose_item(self: &Arc<Self>, item: Item, context: String) {
        match item {
            Item::Route(alias) => self.select_route(&alias, &context),
            Item::Project(alias) => self.open_project(&alias, context),
            Item::Dot => self.prompt(
                Form::Dot,
                &match self.lang {
                    crate::gateway::PhoneLanguage::Chinese => format!(
                        "请发送给 Dot 的内容（{} 分钟内）。返回 取消。",
                        self.timing().menu_minutes
                    ),
                    crate::gateway::PhoneLanguage::English => format!(
                        "Send the text for Dot (within {} min). back to cancel.",
                        self.timing().menu_minutes
                    ),
                },
                &context,
            ),
            Item::Thread(t) => match self.describe_thread(&t) {
                Some(notice) => self.select_after_notice(Target::Thread(t), &notice, &context),
                None => {
                    lock(&self.phone).reset();
                    self.say(
                        &context,
                        self.t("项目授权已撤销。", "The project grant was revoked."),
                    );
                }
            },
        }
    }

    /// Selection, idle time and pending work. Reading status never
    /// extends the selection.
    pub(in crate::gateway) fn status_text(&self) -> String {
        let now = Stamp::now();
        let mut phone = lock(&self.phone);
        let selection = phone.selection(now);
        let mut out = format!(
            "{}{}",
            self.t("纯文本：", "Plain text: "),
            match &selection {
                Some(t) => self.target_label(t),
                None => self.default_alias.as_deref().map_or_else(
                    || self.t("未选择", "nothing selected").to_owned(),
                    |d| self.route_label(d),
                ),
            }
        );
        match phone.idle(now) {
            Some(Idle::Working) => {
                out.push('\n');
                out.push_str(self.t(
                    "该会话有请求在处理，处理期间不计空闲时间。",
                    "A request is in progress here; idle time does not count meanwhile.",
                ));
            }
            // The limit this selection was saved with, which may differ from
            // a newer preference.
            Some(Idle::Minutes(m, limit)) => out.push_str(&match self.lang {
                crate::gateway::PhoneLanguage::Chinese => {
                    format!("\n空闲，约 {m} 分钟后结束选择（空闲上限 {limit} 分钟）。")
                }
                crate::gateway::PhoneLanguage::English => {
                    format!("\nIdle; the selection ends in about {m} min (idle limit {limit} min).")
                }
            }),
            Some(Idle::Ended) => out.push_str(if self.default_alias.is_some() {
                self.t(
                    "\n之前的选择已结束。下一条纯文本不会发送（提醒一次），之后发往安全聊天。",
                    "\nThe previous selection ended. The next plain message is not sent (you get a notice once); after that, plain text goes to the safe chat.",
                )
            } else {
                self.t(
                    "\n之前的选择已结束。下一条纯文本不会发送（提醒一次）；之后请用 /use 或 /ask。",
                    "\nThe previous selection ended. The next plain message is not sent (you get a notice once); after that, use /use or /ask.",
                )
            }),
            None => {}
        }
        let allow = match &selection {
            Some(Target::Thread(t)) => self
                .project(&t.project)
                .map(|p| self.thread_text_allowed(p, &t.thread_id)),
            Some(Target::Route(a)) => self.slot(a).map(|s| s.config.allow_text_reply),
            None => None,
        };
        if let Some(allow) = allow {
            out.push('\n');
            out.push_str(self.reply_mode_line(allow));
        }
        if phone.has_form() {
            out.push('\n');
            out.push_str(self.t(
                "有待输入的内容（返回 取消）。",
                "Waiting for your input (back to cancel).",
            ));
        }
        if phone.loading {
            out.push('\n');
            out.push_str(self.t("正在加载列表。", "Loading a list."));
        }
        drop(phone);
        out.push('\n');
        out.push_str(self.t(
            "（状态查询不会发送消息，也不会延长选择。）",
            "(Status sends nothing and does not extend the selection.)",
        ));
        out
    }

    fn start_new(&self, project: &str, context: &str) {
        let Some(p) = self.project(project) else {
            lock(&self.phone).reset();
            self.say(
                context,
                self.t("项目授权已撤销。", "The project grant was revoked."),
            );
            return;
        };
        let minutes = self.timing().menu_minutes;
        let text = format!(
            "{} {}{}\n{}",
            self.t("在项目", "New conversation in project"),
            p.alias,
            match self.lang {
                crate::gateway::PhoneLanguage::Chinese => format!(
                    " 新建会话：请在 {minutes} 分钟内发送第一条消息。新会话只读、不会请求审批。返回 取消。"
                ),
                crate::gateway::PhoneLanguage::English => format!(
                    ": send the first message within {minutes} min. It is read-only and never asks for approval. back to cancel."
                ),
            },
            self.reply_mode_line(p.allow_text_reply)
        );
        self.prompt(Form::FirstPrompt(p.alias.clone()), &text, context);
    }

    /// Reserved whole-message words.
    pub(in crate::gateway) fn handle_word(self: &Arc<Self>, word: Word, context: String) {
        let now = Stamp::now();
        match word {
            Word::Menu => self.show_root_menu(&context),
            Word::Number(n) => {
                let choice = lock(&self.phone).choose(n, now);
                match choice {
                    Ok(item) => self.choose_item(item, context),
                    Err(ChoiceError::NotListed) => self.say(
                        &context,
                        self.t(
                            "该编号不在当前菜单中；消息未发送。",
                            "That number is not in the current menu; nothing was sent.",
                        ),
                    ),
                    Err(ChoiceError::NoMenu) => self.say(
                        &context,
                        &format!(
                            "{} /say {n}",
                            self.t(
                                "没有有效的菜单（可能已过期），消息未发送。发送 菜单 重新打开；要发送数字本身，请用",
                                "No active menu (it may have expired); nothing was sent. Send menu to reopen, or send the number itself with"
                            )
                        ),
                    ),
                }
            }
            Word::Next => {
                let (list, epoch) = {
                    let mut phone = lock(&self.phone);
                    // The snapshot keeps its page size; menus are re-armed
                    // with the current timeout.
                    (phone.current_list(now), phone.epoch)
                };
                match list {
                    Some(list) if list.page + 1 < list.pages() => self.show_project_page(
                        ProjectList {
                            page: list.page + 1,
                            ..list
                        },
                        &context,
                        epoch,
                    ),
                    Some(_) => self.say(
                        &context,
                        self.t("已经是最后一页。", "This is the last page."),
                    ),
                    None => self.say(
                        &context,
                        self.t(
                            "没有可翻页的列表。发送 菜单。",
                            "No list to page. Send menu.",
                        ),
                    ),
                }
            }
            Word::Back => {
                let one_level = {
                    let mut phone = lock(&self.phone);
                    let up = phone.current_list(now).is_some() || phone.has_form();
                    phone.reset();
                    up
                };
                if one_level {
                    self.show_root_menu(&context);
                } else {
                    self.say(
                        &context,
                        &format!("{} {}", self.t("已返回。", "Back."), self.plain_hint()),
                    );
                }
            }
            Word::Exit => {
                lock(&self.phone).reset();
                self.say(
                    &context,
                    &format!(
                        "{} {}",
                        self.t("已退出菜单并清除选择。", "Menu and selection cleared."),
                        self.plain_hint()
                    ),
                );
            }
            Word::New => {
                let project = {
                    let mut phone = lock(&self.phone);
                    let from_list = phone.current_list(now).map(|l| l.project);
                    from_list.or_else(|| match phone.selection(now) {
                        Some(Target::Thread(t)) => Some(t.project),
                        _ => None,
                    })
                };
                match project {
                    Some(p) => self.start_new(&p, &context),
                    None => {
                        lock(&self.phone).reset();
                        self.say(
                            &context,
                            self.t(
                                "请先在 菜单 中打开一个项目，再发送 新建。",
                                "Open a project from the menu first, then send new.",
                            ),
                        );
                    }
                }
            }
            Word::Rename => {
                let selection = lock(&self.phone).selection(now);
                match selection {
                    Some(Target::Thread(t)) => {
                        let minutes = self.timing().menu_minutes;
                        let text = format!(
                            "{} {}",
                            self.thread_label(&t),
                            match self.lang {
                                crate::gateway::PhoneLanguage::Chinese => format!(
                                    "请发送新标题（最多 40 字，{minutes} 分钟内）。返回 取消。"
                                ),
                                crate::gateway::PhoneLanguage::English => format!(
                                    "send the new title (up to 40 characters, within {minutes} min). back to cancel."
                                ),
                            }
                        );
                        self.prompt(Form::Rename(t), &text, &context);
                    }
                    _ => {
                        lock(&self.phone).reset();
                        self.say(
                            &context,
                            self.t(
                                "只能为已选择的项目会话改名。",
                                "Select a project conversation first.",
                            ),
                        );
                    }
                }
            }
            Word::Status => {
                let text = self.status_text();
                self.say(&context, &text);
            }
            Word::Confirm => {
                let form = lock(&self.phone).take_form(now);
                match form {
                    FormInput::Ready(Form::ConfirmRename(t, title)) => {
                        let gateway = self.clone();
                        thread::spawn(move || {
                            let outcome = gateway.rename_thread(&t, &title);
                            gateway
                                .say(&context, &format!("{} {outcome}", gateway.thread_label(&t)));
                        });
                    }
                    _ => {
                        lock(&self.phone).reset();
                        self.say(
                            &context,
                            self.t(
                                "没有待确认的操作；已清除菜单和选择。",
                                "Nothing to confirm; menu and selection cleared.",
                            ),
                        );
                    }
                }
            }
        }
    }

    /// Ordinary text while an input is pending. Returns false if nothing was
    /// pending, so the caller routes the text normally.
    pub(in crate::gateway) fn handle_form(self: &Arc<Self>, text: &str, context: &str) -> bool {
        let now = Stamp::now();
        let (input, epoch) = {
            let mut phone = lock(&self.phone);
            let input = phone.take_form(now);
            if input != FormInput::None {
                phone.reset();
            }
            (input, phone.epoch)
        };
        let form = match input {
            FormInput::None => return false,
            FormInput::Stale => {
                self.say(
                    context,
                    self.t(
                        "上一个输入提示已过期或未确认送达，这条消息没有发送。发送 菜单 重新开始。",
                        "The input prompt expired or was not delivered; this message was not sent. Send menu to start again.",
                    ),
                );
                return true;
            }
            FormInput::Ready(form) => form,
        };
        match form {
            Form::FirstPrompt(project) => {
                if text.starts_with('/') {
                    self.say(
                        context,
                        self.t(
                            "第一条消息不能以 / 开头；没有新建会话。",
                            "The first message must not start with '/'; nothing was created.",
                        ),
                    );
                    return true;
                }
                let gateway = self.clone();
                let text = text.to_owned();
                let context = context.to_owned();
                thread::spawn(move || {
                    let outcome = gateway.run_new_thread(&project, &text, &context, epoch);
                    gateway.say(&context, &format!("[{project}] {outcome}"));
                });
            }
            Form::Rename(t) => match clean_title(text) {
                Some(title) => {
                    let prompt = format!(
                        "{} {}「{title}」？\n{}",
                        self.t("确认将", "Rename"),
                        self.thread_label(&t),
                        match self.lang {
                            crate::gateway::PhoneLanguage::Chinese => format!(
                                "{} 分钟内回复 确认 执行；返回 取消。",
                                self.timing().confirm().as_secs() / 60
                            ),
                            crate::gateway::PhoneLanguage::English => format!(
                                "Reply confirm within {} min to apply, back to cancel.",
                                self.timing().confirm().as_secs() / 60
                            ),
                        }
                    );
                    self.prompt(Form::ConfirmRename(t, title), &prompt, context);
                }
                None => self.say(
                    context,
                    self.t(
                        "标题无效（1–40 字、单行、不能以 / 开头，也不能包含路径、ID 或密钥）。已取消改名。",
                        "Invalid title (1–40 characters, one line, no leading '/', paths, IDs or secrets). Rename cancelled.",
                    ),
                ),
            },
            Form::ConfirmRename(..) => self.say(
                context,
                self.t(
                    "已取消改名；这条消息没有发送。",
                    "Rename cancelled; this message was not sent anywhere.",
                ),
            ),
            Form::Dot => self.dot_request(text.to_owned(), context.to_owned()),
        }
        true
    }
}
