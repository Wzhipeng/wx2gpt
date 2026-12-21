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
            .cloned()
            .collect();
        if tasks.is_empty() {
            let _ = self.reply(context, &task_views::list(self.lang, &[]));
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
            task_views::list(self.lang, &numbered)
        });
    }

    pub(super) fn show_task(&self, id: u64, context: &str) {
        let task = lock(&self.tasks).get(id).cloned();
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

    pub(super) fn show_today(&self, context: &str) {
        let summary = lock(&self.tasks).summary(crate::gateway::local_day());
        let _ = self.reply(context, &task_views::summary(self.lang, &summary));
    }
}
