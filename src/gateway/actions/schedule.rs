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
impl Gateway {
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
        if !self.replace_actions(rows)
            || self.dispatch_paused()
            || self.access.paused()
            || !self.schedule_enabled()
            || !self.access_current()
        {
            return;
        }
        let target = task.destination.target();
        if self.still_granted(&target) {
            self.deliver_to(target, task.prompt, String::new(), Via::Scheduled)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
