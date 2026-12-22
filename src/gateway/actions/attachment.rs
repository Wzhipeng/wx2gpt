//! The next question belongs only to the most recent acknowledged upload.
//! Keep no CDN ticket after timeout, but don't send a late question to a
//! project with tools either.
use super::*;
use crate::wechat::Incoming;

#[derive(Default)]
pub(super) enum Attachment {
    #[default]
    Empty,
    Waiting {
        input: Box<Incoming>,
        destination: Option<Target>,
        after: Boundary,
        created: Stamp,
    },
    Expired,
}

impl Attachment {
    pub(super) fn expire(&mut self, now: Stamp) {
        if matches!(self, Self::Waiting { created, .. } if !created.fresh(TTL, now)) {
            *self = Self::Expired;
        }
    }
}

impl Gateway {
    pub(in crate::gateway) fn clear_media(&self) {
        let mut actions = lock(&self.actions);
        actions.attachment = Attachment::Empty;
        actions.voice = None;
    }

    pub(in crate::gateway) fn waiting_for_attachment(&self) -> bool {
        !matches!(lock(&self.actions).attachment, Attachment::Empty)
    }

    pub(in crate::gateway) fn attachment_status(&self) -> Option<String> {
        match &lock(&self.actions).attachment {
            Attachment::Empty => None,
            Attachment::Expired => Some(
                self.t(
                    "上一个附件已过期。请重发，或发「取消」回到聊天。",
                    "The attachment expired. Resend it or send cancel to return to chat.",
                )
                .to_owned(),
            ),
            Attachment::Waiting {
                destination: Some(target),
                ..
            } => Some(format!(
                "{} {}",
                self.t(
                    "下一条文字会和文件一起发到",
                    "The next message goes with the file to"
                ),
                self.target_label(target),
            )),
            Attachment::Waiting { .. } => Some(
                self.t(
                    "下一条问题用于临时会话。发「取消」放弃。",
                    "Your next question goes to a temporary chat. Send cancel to discard.",
                )
                .to_owned(),
            ),
        }
    }

    pub(super) fn offer_attachment(&self, input: Incoming, ctx: &str, a: Arrival) {
        let (name, question) = if matches!(input, Incoming::Photo(_)) {
            (
                self.t("收到图片", "Image received"),
                self.t("图里有什么？", "What’s in this image?"),
            )
        } else {
            (
                self.t("收到文件", "File received"),
                self.t("第一行写了什么？", "What does the first line say?"),
            )
        };
        let busy = {
            let phone = lock(&self.phone);
            phone.loading || matches!(phone.waits(), Some(Waits::Choice | Waits::Text))
        };
        let replaced = self.waiting_for_attachment();
        self.clear_media();
        if busy {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "请先完成当前操作，或发「取消」后重发附件。",
                    "Finish the current step or send cancel, then resend the attachment.",
                )),
            );
        }
        let mut msg = Message::head(name);
        if replaced {
            msg = msg.line(self.t("只看最新一份。", "Only the latest attachment will be used."));
        }
        let destination = matches!(&input, Incoming::File(..))
            .then(|| self.file_chat(a))
            .flatten();
        let description = match &destination {
            Some(target) => format!(
                "{} {} · {}",
                self.t("发送到", "Destination"),
                self.target_label(target),
                self.t("沿用会话权限", "existing permissions"),
            ),
            None if matches!(&input, Incoming::File(..)) => self.t(
                "默认聊天可分析短文本。要处理原文件，请切到项目会话再重发。",
                "Default chat can analyze short text. To use the original file, switch to a shared chat and resend it.",
            ).to_owned(),
            None => self.t("在临时会话里分析图片。","The image is analyzed in a temporary chat.").to_owned(),
        };
        msg = msg
            .line(description)
            .section(format!(
                "{} {question}",
                self.t(
                    "2 分钟内另发一句问题，例如",
                    "Send a question within 2 minutes, e.g."
                )
            ))
            .next(self.t(
                "发「分析」看概要，发「取消」放弃。",
                "Send analyze for a summary or cancel to discard.",
            ));
        let next = match self.send_marked(ctx, &msg) {
            Some(after) => Attachment::Waiting {
                input: Box::new(input),
                destination,
                after,
                created: Stamp::now(),
            },
            None => Attachment::Expired,
        };
        lock(&self.actions).attachment = next;
    }

    fn file_chat(&self, a: Arrival) -> Option<Target> {
        self.current_chat(a).filter(|t| {
            self.still_granted(t)
                && match t {
                    Target::Route(alias) => self
                        .slot(alias)
                        .is_some_and(|s| s.config.thread_id.is_some() || s.config.tools.is_some()),
                    Target::Thread(_) => true,
                    Target::Topic(_) => false,
                }
        })
    }

    pub(in crate::gateway) fn ask_attachment(
        self: &Arc<Self>,
        question: &str,
        ctx: &str,
        a: Arrival,
    ) {
        if self.dispatch_paused() || self.access.paused() || !self.access_current() {
            self.clear_media();
            return self.unavailable(ctx);
        }
        let mut actions = lock(&self.actions);
        actions.attachment.expire(Stamp::now());
        if let Attachment::Waiting {
            after, destination, ..
        } = &actions.attachment
        {
            let tip = if !after.admits(a) {
                Some(self.t(
                    "问题发得太快，请再发一次。",
                    "Please send the question again after the prompt.",
                ))
            } else if destination.is_none()
                && self.reviewing.load(std::sync::atomic::Ordering::SeqCst)
            {
                Some(self.t(
                    "上一条还在分析，稍后再发问题。",
                    "Wait for the previous analysis, then ask again.",
                ))
            } else if crate::redaction::secret_in_code(question)
                || crate::redaction::high_risk(question)
            {
                Some(self.t(
                    "问题可能包含密钥，请删除后重发。",
                    "Remove possible secrets and resend your question.",
                ))
            } else {
                None
            };
            if let Some(tip) = tip {
                drop(actions);
                return self.say(ctx, &self.not_sent(tip));
            }
        }
        let item = std::mem::take(&mut actions.attachment);
        drop(actions);
        match item {
            Attachment::Waiting { input, destination, .. } => {
                if destination.as_ref().is_some_and(|t| self.file_chat(a).as_ref() != Some(t)) {
                    return self.say(ctx, &self.not_sent(self.t(
                        "会话已变化。请选好会话后重发文件。",
                        "The destination changed. Choose a conversation and resend the file.",
                    )));
                }
                if let Some(target) = destination {
                    self.deliver_attachment(target, question.to_owned(), ctx.to_owned(), *input);
                } else {
                    self.start_review(review::Review::Media {input, question:question.to_owned()}, ctx);
                }
            },
            Attachment::Empty | Attachment::Expired => self.say(ctx, &self.not_sent(self.t(
                "附件已失效或未收到。请重发附件，等提示后再发问题。",
                "Attachment expired or missing. Resend it and wait for the prompt before asking.",
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gateway::tests::fakes::Rig;

    #[test]
    fn a_late_question_cannot_be_forwarded_to_the_selected_project() {
        let rig = Rig::new();
        rig.send("/use web");
        lock(&rig.gateway.actions).attachment = Attachment::Waiting {
            input: Box::new(Incoming::Unsupported),
            destination: None,
            after: Boundary::OPEN,
            created: Stamp::now().ago(121),
        };
        rig.gateway.expire_actions();
        rig.send("读出第一行");
        assert!(rig.last().contains("附件已失效"));
        assert_eq!(rig.tasks(), 0);
    }

    #[test]
    fn an_unacknowledged_or_early_question_is_not_an_instruction() {
        let rig = Rig::new();
        lock(&rig.gateway.actions).attachment = Attachment::Waiting {
            input: Box::new(Incoming::Unsupported),
            destination: None,
            after: Boundary::at(50, 0),
            created: Stamp::now(),
        };
        rig.send("图里有什么？");
        assert!(rig.last().contains("太快"));
        rig.send("analyze the first page");
        assert!(rig.last().contains("太快"));
        rig.send("分析附件 短码 图里有什么");
        assert!(rig.last().contains("无需指令"));
        assert!(rig.gateway.waiting_for_attachment());
        rig.send("切换");
        assert!(!rig.gateway.waiting_for_attachment());
        assert_eq!(rig.tasks(), 0);
    }
}
