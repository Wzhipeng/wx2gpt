//! Admitted text on its way out: fresh access and pause checks, the busy
//! guard, a background worker, and the single result message. A result
//! for a conversation that is not the current destination says where
//! plain text goes now; it never changes the destination.

use std::sync::Arc;
use std::thread;

use crate::platform::lock;

use super::copy::{Message, NotSent, Outcome};
use super::phone::{Stamp, Target, Where, Why};
use super::ports::Job;
use super::results::ExportDir;
use super::tasks::Via;
use super::{BusyGuard, Gateway, WorkGuard};

impl Gateway {
    /// Sends `text` to `target` once, in the background.
    pub(super) fn deliver_to(
        self: &Arc<Self>,
        target: Target,
        text: String,
        context: String,
        via: Via,
    ) {
        self.dispatch_to(target, text, context, via, None);
    }

    /// As [`Gateway::deliver_to`]; with `export`, the files the task saves
    /// there are sent after the result (`验收`). Dropping it on any refusal
    /// removes the empty folder.
    pub(super) fn dispatch_to(
        self: &Arc<Self>,
        target: Target,
        text: String,
        context: String,
        via: Via,
        export: Option<ExportDir>,
    ) {
        let label = self.target_label(&target);
        if self.dispatch_paused() {
            return self.say(
                &context,
                &Outcome::NotSent(NotSent::Paused).message(self.lang, &label),
            );
        }
        if !self.still_granted(&target) {
            lock(&self.phone).forget(&target, Stamp::now());
            return self.say(&context, &self.denied());
        }
        match target {
            Target::Topic(topic) => self.dot_follow_up(&topic, text, context),
            Target::Route(_) | Target::Thread(_) => {
                self.start_codex(target, label, text, context, via, export)
            }
        }
    }

    fn start_codex(
        self: &Arc<Self>,
        target: Target,
        label: String,
        text: String,
        context: String,
        via: Via,
        export: Option<ExportDir>,
    ) {
        let busy = match &target {
            Target::Route(alias) => match self.slot(alias) {
                Some(slot) => {
                    let mut runtime = lock(&slot.runtime);
                    if runtime.busy {
                        drop(runtime);
                        if via == Via::Scheduled {
                            return self
                                .scheduled_result(&target, &Outcome::NotSent(NotSent::Busy));
                        }
                        return self.say(
                            &context,
                            &Outcome::NotSent(NotSent::Busy).message(self.lang, &label),
                        );
                    }
                    runtime.busy = true;
                    Some(BusyGuard(slot.clone()))
                }
                None => None,
            },
            _ => None,
        };
        let work = WorkGuard::begin(self, &target, label, via);
        let gateway = self.clone();
        thread::spawn(move || {
            let _busy = busy;
            let job = Job {
                target,
                text,
                context,
            };
            let outcome = gateway.runner.run(&gateway, &job, &work);
            work.finish(&outcome);
            drop(work);
            if via == Via::Scheduled {
                gateway.scheduled_result(&job.target, &outcome);
            } else {
                gateway.deliver_result(&job.target, &outcome, &job.context);
            }
            if let Some(export) = export {
                gateway.deliver_exports(&job.target, export, &outcome, &job.context);
            }
        });
    }

    /// The final message for a request to `target`.
    pub(super) fn deliver_result(&self, target: &Target, outcome: &Outcome, context: &str) {
        let label = self.target_label(target);
        self.release(
            &label,
            self.still_granted(target),
            outcome,
            context,
            Some(target),
        );
    }

    /// Sends a finished result, rechecked first. Nothing goes to a changed
    /// binding; a revoked or narrowed grant gets no result; while forwarding
    /// is paused the answer text is held back. `target` adds where plain
    /// text goes now when it differs.
    pub(super) fn release(
        &self,
        label: &str,
        granted: bool,
        outcome: &Outcome,
        context: &str,
        target: Option<&Target>,
    ) {
        if !self.access.bound() {
            return;
        }
        if outcome.reached_codex() && !granted {
            return self.say(
                context,
                &Message::head(self.t("结果没有发回", "Result not sent"))
                    .line(NotSent::Revoked.line(self.lang)),
            );
        }
        let paused = self.dispatch_paused() || self.access.paused();
        let outcome = if paused {
            outcome.without_body()
        } else {
            outcome.clone()
        };
        let now = Stamp::now();
        let place = lock(&self.phone).place(now);
        let elsewhere = target.and_then(|t| self.elsewhere_line(t, &place));
        let message = outcome
            .message(self.lang, label)
            .section_opt(elsewhere.clone());
        let delivered = self.send_marked(context, &message);
        if let (Some(boundary), Some(target), Some(_), false) =
            (delivered, target, elsewhere, paused)
        {
            lock(&self.phone).note_late(target.clone(), boundary, now);
        }
    }

    /// Where plain text goes, when a result arrives for another conversation.
    fn elsewhere_line(&self, target: &Target, place: &Where) -> Option<String> {
        let line = match place {
            Where::Target(current) if current == target => return None,
            Where::Target(current) => match self.lang {
                super::PhoneLanguage::Chinese => {
                    format!("当前仍在聊{}。", self.q(&self.target_label(current)))
                }
                super::PhoneLanguage::English => {
                    format!(
                        "Plain text still goes to {}.",
                        self.q(&self.target_label(current))
                    )
                }
            },
            Where::Default => match (&self.default_alias, target) {
                (Some(d), Target::Route(alias)) if d == alias => return None,
                (Some(d), _) => match self.lang {
                    super::PhoneLanguage::Chinese => {
                        format!("下一条消息将发往{}。", self.q(&self.route_label(d)))
                    }
                    super::PhoneLanguage::English => {
                        format!(
                            "Your next message goes to {}.",
                            self.q(&self.route_label(d))
                        )
                    }
                },
                (None, _) => self
                    .t("当前没有选中会话。", "No conversation is selected.")
                    .to_owned(),
            },
            Where::Paused(Why::Switching) => self
                .t(
                    "转发已暂停，正在切换。",
                    "Forwarding is paused while you switch.",
                )
                .to_owned(),
            Where::Paused(_) => self.t("转发已暂停。", "Forwarding is paused.").to_owned(),
        };
        Some(line)
    }

    /// "商城 · 支付异常　已排队 / 完成后会通知你。", the same first line as
    /// the progress notice and the result. Whether the answer comes back is
    /// said once, with the result.
    pub(super) fn accepted(&self, label: &str) -> Message {
        Message::status(self.lang, label, self.t("已排队", "queued"))
            .line(self.t("完成后会通知你。", "You will hear when it is done."))
    }

    /// The single optional still-working notice for one request.
    pub(super) fn still_working(&self, label: &str, minutes: u64) -> Message {
        Message::status(self.lang, label, self.t("处理中", "working")).line(match self.lang {
            super::PhoneLanguage::Chinese => format!("已 {minutes} 分钟，完成后会通知你。"),
            super::PhoneLanguage::English => {
                format!("{minutes} min so far. You will hear when it is done.")
            }
        })
    }

    /// "没有发送 / 授权已失效，请在 Mac 上重新授权。"
    pub(super) fn denied(&self) -> Message {
        self.not_sent(NotSent::Revoked.line(self.lang))
    }

    /// "没有发送" with one reason line.
    pub(super) fn not_sent(&self, line: &str) -> Message {
        Message::head(self.t("没有发送", "Not sent")).line(line)
    }
}
