//! Bounded task records for the phone: who it was for, how it was sent,
//! its state and times. Never a message body or an answer. Daily counts
//! cover only this run of the gateway, and say since when.

mod journal;
#[cfg(test)]
mod tests;
pub(super) mod views;

use std::collections::VecDeque;

use super::copy::Outcome;
use super::phone::Target;

pub(super) const MAX_TASKS: usize = 50;

/// How a request was addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Via {
    /// Plain text to the selected or default conversation.
    Selected,
    /// "只问": one message to another conversation.
    Once,
    /// A slash command naming the conversation.
    Command,
    /// The first message of a new conversation.
    New,
    Voice,
    File,
    Shortcut,
    Scheduled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum State {
    /// Waiting in this app behind another request for the same chat.
    Waiting,
    /// Being handed to Codex.
    Submitted,
    /// Codex acknowledged it in the conversation's queue.
    Queued,
    /// Its own turn is known to be running.
    Running,
    Succeeded,
    Failed,
    Stopped,
    /// Nothing reached Codex.
    Refused,
    /// It may have reached Codex; the result is not known.
    Unknown,
}

impl State {
    pub fn finished(self) -> bool {
        !matches!(
            self,
            State::Waiting | State::Submitted | State::Queued | State::Running
        )
    }

    pub fn of(outcome: &Outcome) -> State {
        match outcome {
            Outcome::Answer(_)
            | Outcome::Done(_)
            | Outcome::Unverified
            | Outcome::Withheld
            | Outcome::NoAnswer
            | Outcome::Ambiguous
            | Outcome::Renamed => State::Succeeded,
            Outcome::Failed => State::Failed,
            Outcome::Stopped => State::Stopped,
            Outcome::Unknown(_) => State::Unknown,
            Outcome::NotSent(_) => State::Refused,
        }
    }
}

/// The Codex message a queued task sent, so its own turn (and only that
/// turn) can be found again for its changes. Not a body or an answer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Sent {
    pub thread_id: String,
    pub client_id: String,
}

/// A turn code and its route, shown only in the task's detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Control {
    pub alias: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Task {
    pub id: u64,
    /// The safe label of the conversation.
    pub label: String,
    /// Where it went, so its label is hidden once that grant has ended.
    pub target: Option<Target>,
    pub via: Via,
    pub state: State,
    /// Unix seconds.
    pub submitted: u64,
    pub updated: u64,
    pub control: Option<Control>,
    /// Set once the request was queued with its client message ID.
    pub sent: Option<Sent>,
    pub delivery: Option<bool>,
}

/// Finished tasks per state for one local day.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Counts {
    pub succeeded: u32,
    pub failed: u32,
    pub stopped: u32,
    pub refused: u32,
    pub unknown: u32,
}

impl Counts {
    fn add(&mut self, state: State) {
        match state {
            State::Succeeded => self.succeeded += 1,
            State::Failed => self.failed += 1,
            State::Stopped => self.stopped += 1,
            State::Refused => self.refused += 1,
            State::Unknown => self.unknown += 1,
            State::Waiting | State::Submitted | State::Queued | State::Running => {}
        }
    }
}

/// Today's numbers and what they cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Summary {
    pub counts: Counts,
    pub active: usize,
    /// When the gateway started, if that was today: earlier work today is
    /// not counted.
    pub started_today: Option<u64>,
}

pub(super) struct TaskBook {
    tasks: VecDeque<Task>,
    next_id: u64,
    journal: Option<super::storage::Store>,
    started: u64,
    /// The local day the gateway started on.
    started_day: Option<i64>,
    /// The local day `today` counts.
    day: Option<i64>,
    today: Counts,
}

impl TaskBook {
    /// `started`: Unix seconds when the gateway started, on local day
    /// `started_day`.
    pub fn new(started: u64, started_day: Option<i64>) -> TaskBook {
        TaskBook {
            tasks: VecDeque::new(),
            next_id: 1,
            journal: None,
            started,
            started_day,
            day: started_day,
            today: Counts::default(),
        }
    }

    pub fn begin(&mut self, label: String, target: Option<Target>, via: Via, now: u64) -> u64 {
        self.add(label, target, via, now, State::Submitted)
    }

    pub fn add(
        &mut self,
        label: String,
        target: Option<Target>,
        via: Via,
        now: u64,
        state: State,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        if self.tasks.len() >= MAX_TASKS {
            // Drop the oldest finished one; keep running ones listed.
            match self.tasks.iter().rposition(|t| t.state.finished()) {
                Some(i) => {
                    self.tasks.remove(i);
                }
                None => {
                    self.tasks.pop_back();
                }
            }
        }
        self.tasks.push_front(Task {
            id,
            label,
            target,
            via,
            state,
            submitted: now,
            updated: now,
            control: None,
            sent: None,
            delivery: None,
        });
        self.save();
        id
    }

    fn task(&mut self, id: u64) -> Option<&mut Task> {
        self.tasks.iter_mut().find(|t| t.id == id)
    }

    /// Moves a task forward. A finished task never changes again.
    pub fn set(&mut self, id: u64, state: State, now: u64, day: Option<i64>) {
        let Some(task) = self.task(id) else {
            return;
        };
        if task.state.finished() {
            return;
        }
        task.state = state;
        task.updated = now;
        if state.finished() {
            task.control = None;
            self.roll_day(day);
            self.today.add(state);
        }
        self.save();
    }

    pub fn set_control(&mut self, id: u64, control: Option<Control>) {
        if let Some(task) = self.task(id) {
            if !task.state.finished() {
                task.control = control;
            }
        }
    }

    pub fn set_delivery(&mut self, id: u64, confirmed: bool) {
        if let Some(task) = self.task(id) {
            task.delivery = Some(confirmed);
            self.save();
        }
    }

    pub fn set_sent(&mut self, id: u64, sent: Sent) {
        if let Some(task) = self.task(id) {
            task.sent = Some(sent);
            self.save();
        }
    }

    /// `day`: the local calendar day number, compared as a whole.
    fn roll_day(&mut self, day: Option<i64>) {
        if day != self.day {
            self.day = day;
            self.today = Counts::default();
        }
    }

    /// Newest first.
    pub fn list(&self) -> impl Iterator<Item = &Task> {
        self.tasks.iter()
    }

    pub fn get(&self, id: u64) -> Option<&Task> {
        self.tasks.iter().find(|t| t.id == id)
    }

    pub fn summary(&mut self, day: Option<i64>) -> Summary {
        self.roll_day(day);
        Summary {
            counts: self.today,
            active: self.tasks.iter().filter(|t| !t.state.finished()).count(),
            started_today: (day.is_some() && day == self.started_day).then_some(self.started),
        }
    }
}
