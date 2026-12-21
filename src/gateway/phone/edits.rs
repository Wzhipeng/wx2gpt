//! Changes made from the phone: a new conversation in a project and a new
//! title for a project conversation, each confirmed before it is written.

use std::sync::Arc;
use std::thread;

use crate::gateway::copy::{Message, Outcome, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::Gateway;
use crate::platform::lock;

use super::{Form, Stamp, Target, ThreadRef};

impl Gateway {
    /// "新建": the next text starts a new conversation in the open or
    /// selected project. Forwarding pauses until it is sent or cancelled.
    pub(super) fn start_new(&self, context: &str, a: Arrival) {
        let now = Stamp::now();
        let revision = self.access.revision();
        let project = {
            let mut phone = lock(&self.phone);
            let listed = phone
                .snapshot(a, now, revision)
                .and_then(|(_, s)| s.project().map(str::to_owned));
            listed.or_else(|| match phone.selection(now) {
                Some(Target::Thread(t)) => Some(t.project),
                _ => None,
            })
        };
        let Some(p) = project
            .filter(|alias| self.project_granted(alias))
            .and_then(|alias| self.project(&alias).cloned())
        else {
            return self.refuse_navigation(
                Message::head(self.t("先选一个项目", "Choose a project first")).line(
                    match self.lang {
                        PhoneLanguage::Chinese => {
                            format!("发{}打开项目，再发{}。", self.q("切换"), self.q("新建"))
                        }
                        PhoneLanguage::English => format!(
                            "Send {} to open a project, then {}.",
                            self.q("switch"),
                            self.q("new")
                        ),
                    },
                ),
                context,
            );
        };
        self.begin_switch();
        let label = format!(
            "{} · {}",
            self.project_label(&p.alias),
            self.t("新会话", "new conversation")
        );
        let mut msg = Message::head(label).line(self.t(
            "请发第一条消息。新会话只读，不会请求审批。",
            "Send the first message. The new conversation is read-only and never asks for approval.",
        ));
        if !p.allow_text_reply {
            msg = msg.line(self.t("此项目只回传状态。", "This project sends status only."));
        }
        let msg = msg.next(match self.lang {
            PhoneLanguage::Chinese => format!("发{}放弃。", self.q("取消")),
            PhoneLanguage::English => format!("Send {} to stop.", self.q("cancel")),
        });
        self.prompt(Form::FirstPrompt(p.alias.clone()), &msg, context);
    }

    pub(super) fn ask_rename(&self, context: &str) {
        let selection = lock(&self.phone).selection(Stamp::now());
        let Some(Target::Thread(t)) = selection else {
            return self.refuse_navigation(
                Message::head(self.t(
                    "只能给项目里的会话改名",
                    "Only project conversations can be renamed",
                )),
                context,
            );
        };
        let label = self.target_label(&Target::Thread(t.clone()));
        let msg = Message::head(label)
            .line(self.t(
                "请发新标题（最多 40 字）。",
                "Send the new title (up to 40 characters).",
            ))
            .next(match self.lang {
                PhoneLanguage::Chinese => format!("发{}放弃。", self.q("取消")),
                PhoneLanguage::English => format!("Send {} to stop.", self.q("cancel")),
            });
        self.prompt(Form::Rename(t), &msg, context);
    }

    pub(super) fn confirm(self: &Arc<Self>, context: String, a: Arrival) {
        let revision = self.access.revision();
        let pending = {
            let mut phone = lock(&self.phone);
            let form = phone.form(a, Stamp::now(), revision);
            if matches!(form, Some(Form::ConfirmRename(..))) {
                phone.clear_pending();
            }
            form
        };
        let Some(Form::ConfirmRename(t, title)) = pending else {
            return self.refuse_navigation(
                Message::head(self.t("没有要确认的操作", "Nothing to confirm")),
                &context,
            );
        };
        let gateway = self.clone();
        thread::spawn(move || {
            let outcome = gateway.rename_thread(&t, &title);
            let renamed = ThreadRef {
                title: if outcome == Outcome::Renamed {
                    title
                } else {
                    t.title.clone()
                },
                ..t
            };
            let label = gateway.target_label(&Target::Thread(renamed));
            gateway.say(&context, &outcome.message(gateway.lang, &label));
        });
    }
}
