//! Read a single matched answer without resubmitting the request.
use crate::codex::{self, Correlation};
use crate::gateway::{copy::Outcome, intake::Arrival, phone::Target, tasks::State, Gateway};
use crate::platform::lock;
use std::sync::Arc;

impl Gateway {
    fn answer_allowed(&self, target: &Target) -> bool {
        if self.dispatch_paused()
            || self.access.paused()
            || !self.access_current()
            || !self.still_granted(target)
        {
            return false;
        }
        match target {
            Target::Route(a) => self
                .typed_slot(a)
                .is_some_and(|s| s.config.allow_text_reply && s.config.thread_id.is_some()),
            Target::Thread(t) => self
                .project(&t.project)
                .is_some_and(|p| self.thread_text_allowed(p, &t.thread_id)),
            Target::Topic(_) => false,
        }
    }

    pub(in crate::gateway) fn recover(
        self: &Arc<Self>,
        n: Option<usize>,
        context: String,
        a: Arrival,
    ) {
        let task = match self.results_task(n, a) {
            Ok(t) => t,
            Err(why) => return self.say(&context, &self.not_sent(why)),
        };
        let (Some(target), Some(sent)) = (task.target, task.sent) else {
            return self.say(
                &context,
                &self.not_sent(self.t(
                    "仅能取回开启文字回复的共享会话回答。",
                    "Only shared chats with answers enabled support retrieval.",
                )),
            );
        };
        if !matches!(task.state, State::Unknown | State::Succeeded)
            || self.task_thread(&target) != Some(&sent.thread_id)
            || !self.answer_allowed(&target)
        {
            return self.say(
                &context,
                &self.not_sent(self.t(
                    "任务未完成或无权查看回答。",
                    "Task unavailable or answers are disabled.",
                )),
            );
        }
        let g = self.clone();
        std::thread::spawn(move || {
            let Some(_guard) = g.claim_results() else {
                return g.say(
                    &context,
                    &g.not_sent(g.t(
                        "正在回传，请稍后再试。",
                        "Results are busy. Try again shortly.",
                    )),
                );
            };
            let turns = match &target {
                Target::Route(a) => g.typed_slot(a).and_then(|s| g.verified_route_turns(&s)),
                Target::Thread(t) => g.verified_thread_turns(t),
                Target::Topic(_) => None,
            };
            let result = match turns.map(|v| codex::correlate(&v, &sent.client_id)) {
                Some(Correlation::Completed(answer)) => Outcome::Answer(answer),
                Some(Correlation::Failed) => Outcome::Failed,
                _ => return g.say(
                    &context,
                    &g.not_sent(g.t(
                        "未找到可核对的结果。请稍后再查或在 Mac 查看，任务没有重跑。",
                        "No verified result. Try later or check your Mac. The task was not rerun.",
                    )),
                ),
            };
            if !g.codex_side_same(&target) || !g.answer_allowed(&target) {
                return g.say(&context, &g.denied());
            }
            lock(&g.tasks).resolved(task.id, State::of(&result), crate::gateway::now_secs());
            let label = g.task_label(&task.label, task.via, task.id);
            let delivered = g.release(&label, true, &result, &context, Some(&target));
            lock(&g.tasks).set_delivery(task.id, delivered == crate::wechat::Delivery::Confirmed);
        });
    }
}
