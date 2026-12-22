//! Admitted text on its way out: fresh access and pause checks, the busy
//! guard, a background worker, and the single result message. A result
//! for a conversation that is not the current destination says where
//! plain text goes now; it never changes the destination.

pub(super) mod queue;
mod worker;

use std::sync::{mpsc, Arc};
use std::thread;
use std::time::Instant;

use crate::platform::lock;
use crate::wechat::{Delivery, Incoming};

use super::actions::inbox::StagedFile;
use super::copy::{Message, NotSent, Outcome};
use super::phone::{Stamp, Target, Where, Why};
use super::ports::Job;
use super::results::ExportDir;
use super::tasks::{State, Via};
use super::Gateway;
use queue::Pending;

#[derive(Default)]
struct RequestFiles {
    input: Option<StagedFile>,
    export: Option<ExportDir>,
}

impl Gateway {
    pub(super) fn deliver_to(
        self: &Arc<Self>,
        target: Target,
        text: String,
        context: String,
        via: Via,
    ) {
        self.dispatch_to(target, text, context, via, None);
    }

    pub(super) fn dispatch_to(
        self: &Arc<Self>,
        target: Target,
        text: String,
        context: String,
        via: Via,
        export: Option<ExportDir>,
    ) {
        self.enqueue(
            Job {
                target,
                text,
                context,
            },
            via,
            export,
            None,
        );
    }

    pub(super) fn deliver_attachment(
        self: &Arc<Self>,
        target: Target,
        task: String,
        context: String,
        input: Incoming,
    ) {
        let text = if task.is_empty() {
            self.t("请分析这个附件。", "Analyze this attachment.")
                .to_owned()
        } else {
            task
        };
        self.enqueue(
            Job {
                target,
                text,
                context,
            },
            Via::File,
            None,
            Some(input),
        );
    }

    fn enqueue(
        self: &Arc<Self>,
        job: Job,
        via: Via,
        export: Option<ExportDir>,
        input: Option<Incoming>,
    ) {
        let label = self.target_label(&job.target);
        if self.dispatch_paused() || self.access.paused() {
            return self.say(
                &job.context,
                &Outcome::NotSent(NotSent::Paused).message(self.lang, &label),
            );
        }
        if !self.still_granted(&job.target) || !self.access_current() {
            lock(&self.phone).forget(&job.target, Stamp::now());
            return self.say(&job.context, &self.denied());
        }
        if let Target::Topic(topic) = &job.target {
            return self.dot_follow_up(topic, job.text, job.context);
        }
        let key = self.work_key(&job.target);
        let (send_ready, ready) = mpsc::sync_channel(1);
        let target = job.target.clone();
        let context = job.context.clone();
        let now = Instant::now();
        let (task, start) = {
            let mut queue = lock(&self.pending_jobs);
            let position = match queue.position(&key) {
                Ok(v) => v,
                Err(why) => {
                    drop(queue);
                    let result = Outcome::NotSent(why);
                    if via == Via::Scheduled {
                        return self.scheduled_result(&job.target, &result);
                    }
                    return self.say(&job.context, &result.message(self.lang, &label));
                }
            };
            if position != 0 && via == Via::Scheduled {
                drop(queue);
                return self.scheduled_result(&job.target, &Outcome::NotSent(NotSent::Busy));
            }
            let task = lock(&self.tasks).add(
                label.clone(),
                Some(target.clone()),
                via,
                super::now_secs(),
                if position == 0 {
                    State::Submitted
                } else {
                    State::Waiting
                },
            );
            queue.push(
                &key,
                Pending {
                    task,
                    via,
                    job,
                    ready,
                    queued_at: now,
                    last_notice: now,
                },
            );
            (task, position == 0)
        };
        let label = self.task_label(&label, via, task);
        if start {
            let g = self.clone();
            thread::spawn(move || g.follow_queue(&key));
        } else {
            self.progress_update(
                &context,
                &label,
                self.t(
                    "本机已排队，等上一条结束",
                    "waiting for the previous task on this Mac",
                ),
                0,
            );
        }
        if let Some(media) = input {
            if start {
                self.progress_update(
                    &context,
                    &label,
                    self.t("正在接收文件", "reading attachment"),
                    0,
                );
            }
            let g = self.clone();
            thread::spawn(move || {
                let prepared = g.prepare_file(&target, media).map(|file| RequestFiles {
                    input: Some(file),
                    export,
                });
                let _ = send_ready.send(prepared);
            });
        } else {
            let _ = send_ready.send(Ok(RequestFiles {
                input: None,
                export,
            }));
        }
    }

    pub(super) fn sweep_pending_jobs(self: &Arc<Self>) {
        let Some(interval) = self.timing().notice() else {
            return;
        };
        let due = lock(&self.pending_jobs).due(Instant::now(), interval);
        if due.is_empty() {
            return;
        }
        let gateway = self.clone();
        thread::spawn(move || {
            for (id, ctx, elapsed) in due {
                let task = lock(&gateway.tasks)
                    .get(id)
                    .filter(|t| t.state == State::Waiting)
                    .cloned();
                if let Some(task) =
                    task.filter(|t| t.target.as_ref().is_some_and(|t| gateway.still_granted(t)))
                {
                    gateway.progress_update(
                        &ctx,
                        &gateway.task_label(&task.label, task.via, id),
                        gateway.t("本机排队中", "waiting on Mac"),
                        elapsed,
                    );
                }
            }
        });
    }

    pub(super) fn task_label(&self, label: &str, via: Via, id: u64) -> String {
        super::tasks::views::receipt(self.lang, label, via, id)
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
    ) -> Delivery {
        if !self.access.bound() {
            return Delivery::Failed;
        }
        if outcome.reached_codex() && !granted {
            return self.send(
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
        let message = outcome.message(self.lang, label).section_opt(elsewhere);
        self.send(context, &message)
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
        Message::status(self.lang, label, self.t("Codex 已排队", "queued in Codex"))
            .line(self.t("完成后会通知你。", "You will hear when it is done."))
    }

    /// Daily jobs have no inbound context. Use the paired owner's push
    /// channel only while daily tasks are still enabled.
    pub(super) fn progress_update(&self, context: &str, label: &str, status: &str, minutes: u64) {
        if self.dispatch_paused()
            || self.access.paused()
            || !self.access_current()
            || super::runtime::stopping()
        {
            return;
        }
        let mut msg = Message::status(self.lang, label, status);
        if minutes > 0 {
            msg = msg.line(match self.lang {
                super::PhoneLanguage::Chinese => format!("已等待 {minutes} 分钟。"),
                super::PhoneLanguage::English => format!("Waiting for {minutes} min."),
            });
        }
        if !context.is_empty() {
            self.say(context, &msg);
        } else if self.schedule_enabled() {
            let heading = self.t("定时任务", "Daily task");
            let text = format!("{heading} · {}", msg.render());
            let _ = self.outbox.push(&crate::redaction::reply(&text));
        }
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
