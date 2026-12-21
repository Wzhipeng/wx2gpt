//! One-message inputs: the first message of a new conversation, a title, a
//! text for Dot, or one message for another conversation. Each consumes
//! exactly one ordinary message and is never retried.

use std::sync::Arc;
use std::thread;

use crate::codex::projects::clean_title;
use crate::gateway::copy::{Message, PhoneLanguage};
use crate::gateway::tasks::Via;
use crate::gateway::Gateway;
use crate::platform::lock;

use super::{Form, Resume, Stamp};

impl Gateway {
    /// Ordinary text that a pending form consumed.
    pub(in crate::gateway) fn handle_form(
        self: &Arc<Self>,
        form: Form,
        text: String,
        context: String,
    ) {
        match form {
            Form::FirstPrompt(project) => self.first_prompt(project, text, context),
            Form::Rename(t) => match clean_title(&text) {
                Some(title) => {
                    let label = self.target_label(&super::Target::Thread(t.clone()));
                    let msg = Message::head(label)
                        .line(match self.lang {
                            PhoneLanguage::Chinese => format!("改名为{}？", self.q(&title)),
                            PhoneLanguage::English => format!("Rename to {}?", self.q(&title)),
                        })
                        .next(match self.lang {
                            PhoneLanguage::Chinese => format!("回复{}，或发{}。", self.q("确认"), self.q("取消")),
                            PhoneLanguage::English => format!("Reply {}, or send {}.", self.q("confirm"), self.q("cancel")),
                        });
                    self.prompt(Form::ConfirmRename(t, title), &msg, &context);
                }
                None => self.say(
                    &context,
                    &Message::head(self.t("没有改名", "Not renamed")).line(self.t(
                        "标题要 1–40 字、一行，不能以 / 开头，也不能有路径、ID 或密钥。",
                        "A title is 1–40 characters on one line, without a leading /, paths, IDs or secrets.",
                    )),
                ),
            },
            Form::ConfirmRename(..) => self.say(
                &context,
                &Message::head(self.t("已取消改名", "Rename cancelled"))
                    .line(self.t("这条消息没有发送。", "This message was not sent.")),
            ),
            Form::DotText => {
                self.dot_request(text, context);
                self.return_after_form();
            }
            Form::Once(target) => {
                self.deliver_to(target, text, context, Via::Once);
                self.return_after_form();
            }
            Form::Preview(_) => self.say(&context, &self.preview_hint()),
        }
    }

    /// After a one-message send (to Dot or another conversation), plain text
    /// goes back to where it went before, if that is still granted; later
    /// text in the same batch waits.
    fn return_after_form(&self) {
        let resume = lock(&self.phone).resume(Stamp::now());
        let Some(resume) = resume else {
            return;
        };
        if let Some(target) = resume.target() {
            if !self.still_granted(target) {
                lock(&self.phone).forget(target, Stamp::now());
                return;
            }
        }
        if !matches!(resume, Resume::Nothing) {
            let boundary = self.intake.after(crate::platform::now_ms());
            lock(&self.phone).restore(resume, boundary, Stamp::now());
        }
    }

    /// The first message of a new read-only conversation in a project.
    fn first_prompt(self: &Arc<Self>, project: String, text: String, context: String) {
        if text.starts_with('/') {
            return self.say(
                &context,
                &self.not_sent(self.t(
                    "第一条消息不能以 / 开头。",
                    "The first message cannot start with /.",
                )),
            );
        }
        let epoch = lock(&self.phone).epoch;
        let gateway = self.clone();
        thread::spawn(move || {
            let (label, outcome) = gateway.run_new_thread(&project, &text, &context, epoch);
            gateway.release(
                &label,
                gateway.project_granted(&project),
                &outcome,
                &context,
                None,
            );
        });
    }
}
