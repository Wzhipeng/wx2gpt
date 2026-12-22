//! A restart can restore task references, never a question, answer,
//! approval code or pending operation.
use super::{Sent, State, Task, TaskBook, Via, MAX_TASKS};
use crate::gateway::{storage::Destination, Gateway};
use serde::{Deserialize, Serialize};

const FILE: &str = "tasks.json";
const WEEK: u64 = 7 * 86400;

#[derive(Serialize, Deserialize)]
struct Entry {
    #[serde(default)]
    id: Option<u64>,
    to: Destination,
    generation: u64,
    via: Via,
    state: State,
    submitted: u64,
    updated: u64,
    sent: Option<Sent>,
    #[serde(default)]
    delivery: Option<bool>,
}

impl TaskBook {
    pub(super) fn save(&self) {
        let Some(store) = &self.journal else { return };
        let entries: Vec<_> = self
            .list()
            .filter_map(|task| {
                Some(Entry {
                    id: Some(task.id),
                    generation: store.stamp(task.target.as_ref()?)?,
                    to: Destination::of(task.target.as_ref()?)?,
                    via: task.via,
                    state: task.state,
                    submitted: task.submitted,
                    updated: task.updated,
                    sent: task.sent.clone(),
                    delivery: task.delivery,
                })
            })
            .collect();
        if store.save(FILE, &entries).is_err() {
            eprintln!("TASK_HISTORY_UNAVAILABLE");
        }
    }
    pub(in crate::gateway) fn resolved(&mut self, id: u64, state: State, now: u64) {
        if let Some(t) = self.task(id) {
            if t.state == State::Unknown && matches!(state, State::Failed | State::Succeeded) {
                t.state = state;
                t.updated = now;
                self.save()
            }
        }
    }
}

impl Gateway {
    pub(in crate::gateway) fn restore_tasks(&mut self) {
        let Some(store) = self.storage.clone() else {
            return;
        };
        let entries = store
            .read::<Vec<Entry>>(FILE)
            .ok()
            .flatten()
            .unwrap_or_default();
        let view = self.access.view();
        let mut book = crate::platform::lock(&self.tasks);
        book.journal = Some(store.clone());
        book.next_id = entries
            .iter()
            .filter_map(|e| e.id)
            .filter(|id| *id < u64::MAX - 1000)
            .max()
            .unwrap_or(0)
            + 1;
        for e in entries.into_iter().take(MAX_TASKS) {
            let mut target = e.to.target();
            if let crate::gateway::phone::Target::Thread(t) = &mut target {
                if self
                    .project(&t.project)
                    .is_some_and(|p| !self.thread_text_allowed(p, &t.thread_id))
                {
                    t.title = self.t("仅状态", "Status only").into();
                }
            }
            if store.stamp(&target) != Some(e.generation)
                || e.updated > book.started
                || e.submitted > e.updated
                || book.started - e.updated > WEEK
                || !self.granted_in(&*view, &target)
            {
                continue;
            }
            let id =
                e.id.filter(|id| *id > 0 && *id < book.next_id && book.get(*id).is_none())
                    .unwrap_or_else(|| {
                        let next = book.next_id;
                        book.next_id += 1;
                        next
                    });
            book.tasks.push_back(Task {
                id,
                label: self.target_label(&target),
                target: Some(target),
                via: e.via,
                state: if e.state.finished() {
                    e.state
                } else if e.state == State::Waiting {
                    State::Refused
                } else {
                    State::Unknown
                },
                submitted: e.submitted,
                updated: e.updated,
                control: None,
                sent: e.sent,
                delivery: e.delivery,
            });
        }
    }
}
