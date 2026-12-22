//! Read-only reports on the phone: recent tasks, one task's detail and
//! today's summary. Showing them never changes where text goes.

use crate::gateway::copy::Message;
use crate::gateway::tasks::{views as task_views, Task};
use crate::gateway::Gateway;
use crate::platform::lock;

use super::{Item, Purpose};

impl Gateway {
    pub(super) fn show_tasks(&self, context: &str) {
        let tasks: Vec<_> = lock(&self.tasks)
            .list()
            .take(task_views::LIST_LIMIT)
            .map(|t| self.shown_task(t))
            .collect();
        let show = |list: String| {
            if self.reviewing.load(std::sync::atomic::Ordering::SeqCst) {
                format!(
                    "{}\n\n{list}",
                    self.t(
                        "正在分析附件或告警。",
                        "An attachment or alert is being analyzed."
                    )
                )
            } else {
                list
            }
        };
        if tasks.is_empty() {
            let _ = self.reply(context, &show(task_views::list(self.lang, &[])));
            return;
        }
        let entries = tasks.iter().map(|t| Item::Task(t.id)).collect();
        self.offer_menu(Purpose::Tasks, entries, None, context, |items| {
            let numbered: Vec<(usize, &Task)> = items
                .iter()
                .filter_map(|(n, item)| match item {
                    Item::Task(id) => tasks.iter().find(|t| t.id == *id).map(|t| (*n, t)),
                    _ => None,
                })
                .collect();
            show(task_views::list(self.lang, &numbered))
        });
    }

    pub(super) fn show_task(&self, id: u64, context: &str) {
        let task = lock(&self.tasks).get(id).map(|t| self.shown_task(t));
        match task {
            Some(task) => {
                let _ = self.reply(context, &task_views::detail(self.lang, &task));
            }
            None => self.say(
                context,
                &Message::head(self.t("这个任务已不在列表里", "That task is no longer listed")),
            ),
        }
    }

    /// A task as the phone may see it: once its grant has ended (expired
    /// or revoked), its conversation title and controls are hidden.
    fn shown_task(&self, task: &Task) -> Task {
        let mut shown = task.clone();
        if task.target.as_ref().is_some_and(|t| !self.still_granted(t)) {
            shown.label = self.t("已结束的授权", "Ended access").to_owned();
            shown.control = None;
        }
        shown
    }

    pub(super) fn show_today(&self, context: &str) {
        let summary = lock(&self.tasks).summary(crate::gateway::local_day());
        let _ = self.reply(context, &task_views::summary(self.lang, &summary));
    }
}
