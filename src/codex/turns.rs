//! Correlate queued turns by client ID and managed events by thread and turn.
use serde_json::Value;

fn items(turn: &Value) -> impl Iterator<Item = &Value> {
    turn.get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn item_type(item: &Value) -> Option<&str> {
    item.get("type").and_then(Value::as_str)
}

fn is_final_answer(item: &Value) -> bool {
    item_type(item) == Some("agentMessage")
        && item.get("phase").and_then(Value::as_str) == Some("final_answer")
}

/// The single final-answer message of a turn.
fn final_answer(turn: &Value) -> Option<&str> {
    let mut finals = items(turn).filter(|i| is_final_answer(i));
    let first = finals.next()?;
    if finals.next().is_some() {
        return None;
    }
    first.get("text").and_then(Value::as_str)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Correlation {
    Pending,
    Completed(String),
    Failed,
    Ambiguous,
}

/// Finds the turn whose user message carries our clientId. It must be the
/// only such turn, contain no other user message, and (when completed) have
/// exactly one final answer. "interrupted" in independent history can be
/// misleading for a live GUI turn, so it counts as pending.
pub fn correlate(list: &Value, client_id: &str) -> Correlation {
    let Some(data) = list.get("data").and_then(Value::as_array) else {
        return Correlation::Pending;
    };
    let ours: Vec<&Value> = data
        .iter()
        .filter(|t| {
            items(t).any(|i| {
                item_type(i) == Some("userMessage")
                    && i.get("clientId").and_then(Value::as_str) == Some(client_id)
            })
        })
        .collect();
    let [turn] = ours.as_slice() else {
        return if ours.is_empty() {
            Correlation::Pending
        } else {
            Correlation::Ambiguous
        };
    };
    let turn: &Value = turn;
    if items(turn)
        .filter(|i| item_type(i) == Some("userMessage"))
        .count()
        != 1
    {
        return Correlation::Ambiguous;
    }
    match turn.get("status").and_then(Value::as_str) {
        Some("completed") => match final_answer(turn) {
            Some(text) => Correlation::Completed(text.to_owned()),
            None => Correlation::Ambiguous,
        },
        Some("failed") => Correlation::Failed,
        _ => Correlation::Pending,
    }
}

/// Whether the turn carrying our client ID is shown in progress (running,
/// or waiting for approval or input). Other turns never count.
pub fn ours_in_progress(list: &Value, client_id: &str) -> bool {
    list.get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .any(|t| {
            t.get("status").and_then(Value::as_str) == Some("inProgress")
                && items(t).any(|i| {
                    item_type(i) == Some("userMessage")
                        && i.get("clientId").and_then(Value::as_str) == Some(client_id)
                })
        })
}

/// Start/end times of each turn on a `thread/turns/list` page (Unix
/// seconds). `None` for a malformed page.
pub fn turn_times(list: &Value) -> Option<Vec<crate::gateway::timing::TurnTimes>> {
    let data = list.get("data").and_then(Value::as_array)?;
    Some(
        data.iter()
            .map(|t| crate::gateway::timing::TurnTimes {
                started: t.get("startedAt").and_then(Value::as_u64),
                completed: t.get("completedAt").and_then(Value::as_u64),
                in_progress: t.get("status").and_then(Value::as_str) == Some("inProgress"),
            })
            .collect(),
    )
}

/// Whether the queue page (`thread/queue/list`) holds our submission. Only
/// `clientUserMessageId` is inspected; payloads are never read.
pub fn queued(list: &Value, client_id: &str) -> Option<bool> {
    let data = list.get("data").and_then(Value::as_array)?;
    Some(
        data.iter()
            .any(|q| q.get("clientUserMessageId").and_then(Value::as_str) == Some(client_id)),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEnd {
    Completed(Option<String>),
    Ambiguous,
    Interrupted,
    Failed,
}

/// Follows one managed turn through item/completed and turn/completed
/// notifications, matched on exact thread and turn ids.
#[derive(Debug)]
pub struct TurnTracker {
    thread_id: String,
    turn_id: String,
    answer: Option<String>,
    ambiguous: bool,
    end: Option<String>,
}

impl TurnTracker {
    pub fn new(thread_id: &str, turn_id: &str) -> TurnTracker {
        TurnTracker {
            thread_id: thread_id.to_owned(),
            turn_id: turn_id.to_owned(),
            answer: None,
            ambiguous: false,
            end: None,
        }
    }

    pub fn observe(&mut self, ev: &Value) {
        let thread = ev.pointer("/params/threadId").and_then(Value::as_str);
        if thread != Some(self.thread_id.as_str()) || self.end.is_some() {
            return;
        }
        match ev.get("method").and_then(Value::as_str) {
            Some("item/completed") => {
                let turn = ev.pointer("/params/turnId").and_then(Value::as_str);
                if let (Some(t), Some(item)) = (turn, ev.pointer("/params/item")) {
                    if t == self.turn_id && is_final_answer(item) {
                        match item.get("text").and_then(Value::as_str) {
                            Some(text) if !text.trim().is_empty() && self.answer.is_none() => {
                                self.answer = Some(text.to_owned());
                            }
                            _ => self.ambiguous = true,
                        }
                    }
                }
            }
            Some("turn/completed")
                if ev.pointer("/params/turn/id").and_then(Value::as_str)
                    == Some(self.turn_id.as_str()) =>
            {
                let status = ev.pointer("/params/turn/status").and_then(Value::as_str);
                self.end = Some(status.unwrap_or("").to_owned());
            }
            _ => {}
        }
    }

    pub fn outcome(&self) -> Option<TurnEnd> {
        Some(match self.end.as_deref()? {
            "completed" if self.ambiguous => TurnEnd::Ambiguous,
            "completed" => TurnEnd::Completed(self.answer.clone()),
            "interrupted" => TurnEnd::Interrupted,
            _ => TurnEnd::Failed,
        })
    }
}
