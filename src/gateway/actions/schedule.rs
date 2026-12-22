use super::*;

pub(super) fn parse_time(value: &str) -> Option<u32> {
    let (h, m) = value.split_once([':', '：'])?;
    if h.len() > 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|v| v.is_ascii_digit()) {
        return None;
    }
    let hour = h.parse::<u32>().ok()?;
    let minute = m.parse::<u32>().ok()?;
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}
impl Shortcut {
    fn claim(&mut self, now: LocalTime) -> bool {
        if self.minute == Some(now.minute) && self.last_day < now.day {
            self.last_day = now.day;
            return true;
        }
        false
    }
}
/// A single end-to-end check of the selected project's scheduled path.
/// Never stored or restored, and never runs arbitrary text from the phone.
pub(super) struct Check {
    target: Target,
    created: Stamp,
}

impl Gateway {
    pub(super) fn schedule_check(&self, context: &str, arrival: Arrival) {
        if !self.schedule_enabled() || self.dispatch_paused() || self.access.paused() {
            return self.say(
                context,
                &self.not_sent(self.t(
                    "请在 Mac 开启定时任务并恢复转发。",
                    "Enable daily tasks and resume forwarding on your Mac.",
                )),
            );
        }
        let Some(target) = self.current_chat(arrival).filter(|t| self.still_granted(t)) else {
            return self.unavailable(context);
        };
        if matches!(&target,Target::Route(alias) if self.slot(alias).is_none_or(|s|s.config.thread_id.is_none()))
        {
            return self.say(
                context,
                &self.not_sent(self.t(
                    "发「切换」选一个项目会话，再发「定时测试」。",
                    "Send switch, choose a project chat and send test-schedule again.",
                )),
            );
        }
        if lock(&self.actions).scheduled_check.is_some() {
            return self.say(
                context,
                &Message::head(self.t("已有定时测试在等待。", "A test is already scheduled.")),
            );
        }
        let note = Message::status(
            self.lang,
            &self.target_label(&target),
            self.t("定时测试", "Schedule check"),
        )
        .line(self.t(
            "1 分钟后请 Codex 回复一次，不会每天重复。",
            "Codex will be asked to reply once in one minute.",
        ))
        .next(self.t("发「取消」可停止测试。", "Send cancel to stop the test."));
        if self.send_marked(context, &note).is_some() {
            lock(&self.actions).scheduled_check = Some(Check {
                target,
                created: Stamp::now(),
            });
        }
    }

    fn run_check(self: &Arc<Self>, now: Stamp, ready: bool) {
        let actions = lock(&self.actions);
        let Some(check) = actions.scheduled_check.as_ref() else {
            return;
        };
        let created = check.created;
        drop(actions);
        let enabled = self.schedule_enabled() && !self.dispatch_paused() && !self.access.paused();
        let mut actions = lock(&self.actions);
        if !enabled || !created.fresh(Duration::from_secs(120), now) {
            actions.scheduled_check = None;
            return;
        }
        if !ready || created.fresh(Duration::from_secs(60), now) {
            return;
        }
        let Some(Check { target, .. }) = actions.scheduled_check.take() else {
            return;
        };
        drop(actions);
        let prompt = self.t(
            "定时测试。请勿调用工具或修改文件，只回复「定时测试通过」。",
            "Schedule check. Do not use tools or edit files. Reply only with Schedule check passed.",
        );
        self.run_scheduled(target, prompt.to_owned());
    }

    pub(in crate::gateway) fn scheduled_result(
        &self,
        target: &Target,
        result: &crate::gateway::copy::Outcome,
    ) {
        if super::super::runtime::stopping()
            || !self.access_current()
            || self.dispatch_paused()
            || self.access.paused()
            || !self.schedule_enabled()
            || !self.still_granted(target)
        {
            return;
        }
        let label = format!(
            "{} · {}",
            self.t("定时任务", "Daily task"),
            self.target_label(target)
        );
        let msg = result.message(self.lang, &label).next(self.t(
            "当前聊天未切换。发「任务」看详情。",
            "Chat unchanged. Send tasks for details.",
        ));
        let _ = self.outbox.push(&crate::redaction::reply(&msg.render()));
    }

    pub(in crate::gateway) fn schedule_enabled(&self) -> bool {
        self.access.schedules_enabled()
    }

    pub(in crate::gateway) fn run_due(self: &Arc<Self>) {
        let Some(now) = LocalTime::now() else { return };
        let ready = self.intake.last_ok_ms().is_some_and(|ms| {
            platform::now_ms()
                .checked_sub(ms)
                .is_some_and(|d| d < 90_000)
        });
        self.run_check(Stamp::now(), ready);
        if !ready {
            return;
        }
        let mut actions = lock(&self.actions);
        if actions.checked == Some((now.day, now.minute)) {
            return;
        }
        actions.checked = Some((now.day, now.minute));
        if !actions
            .saved
            .iter()
            .any(|row| row.minute == Some(now.minute))
        {
            return;
        }
        let mut rows = actions.saved.clone();
        drop(actions);
        let Some(row) = rows.iter_mut().find(|row| row.minute == Some(now.minute)) else {
            return;
        };
        if !row.claim(now) {
            return;
        }
        let task = row.clone();
        if self.replace_actions(rows) {
            self.run_scheduled(task.destination.target(), task.prompt);
        }
    }

    fn run_scheduled(self: &Arc<Self>, target: Target, prompt: String) {
        if self.dispatch_paused()
            || self.access.paused()
            || !self.schedule_enabled()
            || !self.access_current()
        {
            return;
        }
        if self.still_granted(&target) {
            self.deliver_to(target, prompt, String::new(), Via::Scheduled)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_runs_once_in_the_selected_project_or_is_discarded() {
        use crate::gateway::tests::fakes::Rig;
        use std::sync::atomic::Ordering;
        for action in ["run", "cancel", "disabled", "offline", "revoked"] {
            let rig = Rig::new();
            rig.access.schedules.store(true, Ordering::SeqCst);
            rig.send("定时测试");
            assert!(rig.last().contains("切换"));
            rig.send("/use web");
            rig.send("定时测试");
            assert!(rig.last().contains("1 分钟后"));
            rig.send("定时测试");
            assert!(rig.last().contains("已有"));
            let start = lock(&rig.gateway.actions)
                .scheduled_check
                .as_ref()
                .unwrap()
                .created;
            let after = |secs| start.shifted(Duration::from_secs(secs), false);
            rig.gateway.run_check(after(59), true);
            assert_eq!(rig.tasks(), 0);
            match action {
                "cancel" => rig.send("取消"),
                "disabled" => rig.access.schedules.store(false, Ordering::SeqCst),
                "revoked" => rig.access.expire("web"),
                _ => {}
            }
            rig.gateway.run_check(after(61), action != "offline");
            rig.gateway.run_check(after(121), true);
            assert_eq!(rig.tasks(), usize::from(action == "run"), "{action}");
            assert!(lock(&rig.gateway.actions).scheduled_check.is_none());
        }
    }

    #[test]
    fn only_the_due_minute_and_day_can_run_once() {
        assert_eq!(parse_time("9：05"), Some(545));
        for bad in ["1:7", "25:01", "00:60", "-1:12", "12:01:00"] {
            assert_eq!(parse_time(bad), None)
        }
        let mut job = Shortcut {
            name: "report".into(),
            prompt: "status".into(),
            generation: 0,
            destination: Destination::Chat("web".into()),
            minute: Some(545),
            last_day: 2,
        };
        let time = |day, minute| LocalTime {
            day,
            minute,
            offset: 0,
        };
        assert!(!job.claim(time(3, 544)));
        assert!(job.claim(time(3, 545)));
        let mut restored: Shortcut =
            serde_json::from_slice(&serde_json::to_vec(&job).unwrap()).unwrap();
        assert!(!restored.claim(time(3, 545)));
        assert!(!restored.claim(time(2, 545)));
        assert!(!restored.claim(time(4, 546)));
        assert!(restored.claim(time(5, 545)));
    }
}
