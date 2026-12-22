//! Choosing and leaving destinations. A menu, prompt or destination becomes
//! usable only after WeChat confirmed its delivery, and only for messages
//! received after that. Any switch attempt, and any navigation word that
//! fails, pauses forwarding until it is finished or cancelled; nothing
//! falls back on its own.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use crate::gateway::config::RouteMode;
use crate::gateway::copy::{Message, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::Gateway;
use crate::platform::lock;

use super::{ChoiceError, Form, Item, Purpose, Resume, Snapshot, Stamp, Target, Why};

/// Clears the background-load flag however the loader ends.
pub(in crate::gateway) struct LoadingGuard<'a>(pub(in crate::gateway) &'a Gateway);

impl Drop for LoadingGuard<'_> {
    fn drop(&mut self) {
        self.0.loading.store(false, Ordering::SeqCst);
    }
}

impl Gateway {
    /// Timing and access revision for a new menu or prompt.
    pub(super) fn offer_terms(&self, ttl: Duration) -> (Stamp, Duration, u64) {
        (Stamp::now(), ttl, self.access.revision())
    }

    /// Sends what was offered under `epoch` and arms it on confirmed delivery.
    pub(in crate::gateway) fn deliver_offer(&self, context: &str, text: &str, epoch: u64) -> bool {
        let delivered = self.reply_marked(context, text);
        if let Some(boundary) = delivered {
            lock(&self.phone).arm(epoch, boundary);
        }
        delivered.is_some()
    }

    /// Offers a one-message prompt.
    pub(in crate::gateway) fn prompt(&self, form: Form, text: &Message, context: &str) {
        let timing = self.timing();
        let ttl = match form {
            Form::ConfirmRename(..) => timing.confirm(),
            _ => timing.menu(),
        };
        let epoch = lock(&self.phone).offer_form(form, self.offer_terms(ttl));
        self.deliver_offer(context, &text.render(), epoch);
    }

    /// Offers a numbered menu; `render` gets the numbered items.
    pub(in crate::gateway) fn offer_menu(
        &self,
        purpose: Purpose,
        entries: Vec<Item>,
        snapshot: Option<Snapshot>,
        context: &str,
        render: impl FnOnce(&[(usize, Item)]) -> String,
    ) {
        let terms = self.offer_terms(self.timing().menu());
        let offered = lock(&self.phone).offer_menu(purpose, entries, snapshot, terms);
        match offered {
            Some((epoch, items)) => {
                self.deliver_offer(context, &render(&items), epoch);
            }
            None => self.refuse_navigation(
                Message::head(self.t("菜单开得太频繁", "Too many menus")).line(self.t(
                    "请过几分钟再打开。",
                    "Please open it again in a few minutes.",
                )),
                context,
            ),
        }
    }

    /// Pauses forwarding for a switch attempt.
    pub(super) fn begin_switch(&self) {
        let mut phone = lock(&self.phone);
        phone.clear_pending();
        phone.pause(Why::Switching, Stamp::now());
    }

    /// A navigation word that could not be carried out. Forwarding pauses
    /// until an explicit cancel, switch or exit, so text meant for a new
    /// destination never reaches the old one.
    pub(in crate::gateway) fn refuse_navigation(&self, msg: Message, context: &str) {
        let resume = {
            let mut phone = lock(&self.phone);
            phone.pause(Why::Switching, Stamp::now());
            phone.resume(Stamp::now())
        };
        self.say(
            context,
            &msg.line(self.paused_line(Why::Switching))
                .next(self.paused_next(Why::Switching, resume)),
        );
    }

    /// Makes `target` the destination once `notice` is confirmed delivered.
    /// Forwarding stays paused if it is not, or if the user moved on.
    pub(in crate::gateway) fn activate_after(
        &self,
        target: Target,
        notice: &Message,
        context: &str,
    ) {
        let epoch = {
            let mut phone = lock(&self.phone);
            phone.pause(Why::Switching, Stamp::now());
            phone.epoch
        };
        let delivered = self.send_marked(context, notice);
        let key = self.work_key(&target);
        let idle = self.timing().idle();
        let mut phone = lock(&self.phone);
        if phone.epoch != epoch {
            return;
        }
        match delivered {
            Some(boundary) => phone.activate(target, key, boundary, Stamp::now(), idle),
            None => phone.pause(Why::Unconfirmed, Stamp::now()),
        }
    }

    /// Restores what a cancelled switch suspended, once the notice is delivered.
    pub(super) fn restore_after(&self, resume: Resume, notice: &Message, context: &str) {
        let epoch = lock(&self.phone).epoch;
        let delivered = self.send_marked(context, notice);
        let mut phone = lock(&self.phone);
        if let (Some(boundary), true) = (delivered, phone.epoch == epoch) {
            phone.restore(resume, boundary, Stamp::now());
        }
    }

    /// What a selected conversation may do, under its confirmation.
    pub(super) fn permission_note(&self, target: &Target) -> Option<String> {
        let (managed, allow_text) = match target {
            Target::Route(alias) => {
                let slot = self.slot(alias)?;
                (
                    (slot.config.mode == RouteMode::Managed).then_some(slot.config.tools),
                    slot.config.allow_text_reply,
                )
            }
            Target::Thread(t) => {
                let p = self.project(&t.project)?;
                (None, self.thread_text_allowed(p, &t.thread_id))
            }
            Target::Topic(_) => return None,
        };
        let access = if let Some(tools) = managed {
            self.managed_note(tools)
        } else {
            self.t(
                "沿用原会话权限，可能修改文件。",
                "Keeps the conversation's own permissions; it may change files.",
            )
        };
        Some(if allow_text {
            access.to_owned()
        } else {
            format!(
                "{access}\n{}",
                self.t("此会话只回传状态。", "It sends status only.")
            )
        })
    }

    /// Selects a target after a fresh access check.
    pub(in crate::gateway) fn switch_to(&self, target: Target, context: &str) {
        if !self.still_granted(&target) {
            lock(&self.phone).forget(&target, Stamp::now());
            return self.say(context, &self.denied());
        }
        let notice = Message::head(self.target_label(&target))
            .line(self.t("已切换，可直接提问。", "Switched. Ask away."))
            .line(self.history_hint(Some(&target)))
            .section_opt(self.permission_note(&target));
        self.activate_after(target, &notice, context);
    }

    pub(super) fn choose_number(self: &Arc<Self>, n: usize, context: String, a: Arrival) {
        let choice = lock(&self.phone).choose(n, a, Stamp::now(), self.access.revision());
        let refusal = match choice {
            Ok((purpose, item)) => return self.on_choice(purpose, item, context),
            Err(ChoiceError::NoMenu) => self
                .not_sent(self.t("现在没有可选的菜单。", "There is no menu to choose from."))
                .line(match self.lang {
                    PhoneLanguage::Chinese => {
                        format!("要发数字本身，请发{}。", self.q(&format!("原文：{n}")))
                    }
                    PhoneLanguage::English => format!(
                        "To send the number itself, send {}.",
                        self.q(&format!("literal: {n}"))
                    ),
                }),
            Err(ChoiceError::Unconfirmed) => self
                .not_sent(self.t(
                    "菜单没有确认送达。",
                    "The menu was not confirmed as delivered.",
                ))
                .line(self.reopen()),
            Err(ChoiceError::Expired) => self.not_sent(&match self.lang {
                PhoneLanguage::Chinese => format!("选择已过期，请发{}重选。", self.q("切换")),
                PhoneLanguage::English => format!(
                    "The choice expired. Send {} to choose again.",
                    self.q("switch")
                ),
            }),
            Err(ChoiceError::Early) => self.not_sent(self.t(
                "这条早于菜单送达，请重新回复编号。",
                "This was sent before the menu arrived; reply with the number again.",
            )),
            Err(ChoiceError::Outdated) => self
                .not_sent(self.t(
                    "授权有变化，这个菜单已失效。",
                    "Access changed, so this menu no longer applies.",
                ))
                .line(self.reopen()),
            Err(ChoiceError::NotListed) => self
                .not_sent(self.t("菜单里没有这个编号。", "That number is not in the menu."))
                .line(self.choose_or_cancel_line()),
        };
        self.refuse_navigation(refusal, &context);
    }

    pub(super) fn reopen(&self) -> String {
        match self.lang {
            PhoneLanguage::Chinese => format!("发{}重新打开。", self.q("切换")),
            PhoneLanguage::English => format!("Send {} to open it again.", self.q("switch")),
        }
    }

    pub(super) fn choose_or_cancel_line(&self) -> String {
        match self.lang {
            PhoneLanguage::Chinese => format!("回复菜单里的编号，或发{}。", self.q("取消")),
            PhoneLanguage::English => format!(
                "Reply with a number from the menu, or send {}.",
                self.q("cancel")
            ),
        }
    }

    /// What a chosen item does depends on the menu it came from.
    pub(super) fn on_choice(self: &Arc<Self>, purpose: Purpose, item: Item, context: String) {
        if !purpose.read_only() || matches!(item, Item::Topic(_)) {
            self.clear_media();
        }
        match (purpose, item) {
            (Purpose::Switch, Item::Target(t)) => self.switch_to(t, &context),
            (Purpose::Once, Item::Target(t)) => self.arm_once(t, &context),
            (purpose @ (Purpose::Switch | Purpose::Once), Item::Project(alias)) => {
                self.open_project(&alias, purpose, context)
            }
            (_, Item::DotPrompt) => self.dot_prompt(&context),
            (_, Item::Task(id)) => self.show_task(id, &context),
            (_, Item::Topic(topic)) => self.preview(topic, &context),
            (_, Item::Target(_) | Item::Project(_)) => self.refuse_navigation(
                self.not_sent(self.t("这个编号不能在这里用。", "That number cannot be used here.")),
                &context,
            ),
        }
    }

    /// "只问": the next plain message goes to `target`, once.
    pub(super) fn arm_once(&self, target: Target, context: &str) {
        if !self.still_granted(&target) {
            lock(&self.phone).forget(&target, Stamp::now());
            return self.say(context, &self.denied());
        }
        let resume = lock(&self.phone).resume(Stamp::now());
        let back = match &resume {
            Some(Resume::Selection(s)) => Some(self.target_label(&s.target)),
            Some(Resume::Default) => self.default_label(),
            _ => None,
        };
        let head = match self.lang {
            PhoneLanguage::Chinese => format!("仅下一条 · {}", self.target_label(&target)),
            PhoneLanguage::English => format!("Next message only · {}", self.target_label(&target)),
        };
        let line = match (back, self.lang) {
            (Some(b), PhoneLanguage::Chinese) => format!("之后回到{}。", self.q(&b)),
            (Some(b), PhoneLanguage::English) => format!("Then back to {}.", self.q(&b)),
            (None, _) => self
                .t("之后转发保持暂停。", "Forwarding stays paused afterwards.")
                .to_owned(),
        };
        let msg = Message::head(head)
            .line(line)
            .section_opt(self.permission_note(&target));
        self.prompt(Form::Once(target), &msg, context);
    }

    /// Drops what is pending and returns to the suspended destination after
    /// a fresh check.
    pub(super) fn cancel(&self, context: &str) {
        let pending = self.cancel_actions();
        let (had, resume) = {
            let mut phone = lock(&self.phone);
            (phone.clear_pending(), phone.resume(Stamp::now()))
        };
        let head = self.t("已取消", "Cancelled");
        match resume {
            Some(Resume::Selection(s)) if self.still_granted(&s.target) => {
                let line = match self.lang {
                    PhoneLanguage::Chinese => {
                        format!("继续{}。", self.q(&self.target_label(&s.target)))
                    }
                    PhoneLanguage::English => {
                        format!("Back to {}.", self.q(&self.target_label(&s.target)))
                    }
                };
                self.restore_after(
                    Resume::Selection(s),
                    &Message::head(head).line(line),
                    context,
                );
            }
            Some(Resume::Selection(s)) => {
                lock(&self.phone).forget(&s.target, Stamp::now());
                self.say(context, &self.denied());
            }
            Some(Resume::Default) => {
                let line = match self.default_label() {
                    Some(d) => match self.lang {
                        PhoneLanguage::Chinese => format!("消息发往{}。", self.q(&d)),
                        PhoneLanguage::English => format!("Plain text goes to {}.", self.q(&d)),
                    },
                    None => self
                        .t("没有选中会话。", "No conversation is selected.")
                        .to_owned(),
                };
                self.restore_after(Resume::Default, &Message::head(head).line(line), context);
            }
            Some(Resume::Nothing) => self.say(
                context,
                &Message::head(head)
                    .line(self.t("转发仍暂停。", "Forwarding stays paused."))
                    .next(self.switch_or_exit()),
            ),
            None if had || pending => self.say(context, &Message::head(head)),
            None => self.say(
                context,
                &Message::head(self.t("没有要取消的", "Nothing to cancel")),
            ),
        }
    }

    /// Back to the default destination; clears pending input and the
    /// previous-target shortcut.
    pub(super) fn exit(&self, context: &str) {
        let epoch = {
            let mut phone = lock(&self.phone);
            phone.clear_pending();
            phone.pause(Why::Switching, Stamp::now());
            phone.epoch
        };
        let line = match self.default_label() {
            Some(d) => match self.lang {
                PhoneLanguage::Chinese => format!("消息发往{}。", self.q(&d)),
                PhoneLanguage::English => format!("Plain text goes to {}.", self.q(&d)),
            },
            None => self
                .t(
                    "纯文本不会转发，请用 /ask 别名 内容。",
                    "Plain text is not forwarded; use /ask ALIAS TEXT.",
                )
                .to_owned(),
        };
        let delivered = self.send_marked(
            context,
            &Message::head(self.t("已退出", "Exited")).line(line),
        );
        let mut phone = lock(&self.phone);
        if phone.epoch == epoch {
            match delivered {
                Some(boundary) => phone.set_default(boundary),
                None => phone.pause(Why::Unconfirmed, Stamp::now()),
            }
        }
    }

    pub(super) fn go_previous(&self, context: &str) {
        let previous = lock(&self.phone).previous();
        match previous {
            Some(target) => {
                self.begin_switch();
                self.switch_to(target, context);
            }
            None => self.refuse_navigation(
                Message::head(self.t("没有上一个会话", "No previous conversation")),
                context,
            ),
        }
    }
}
