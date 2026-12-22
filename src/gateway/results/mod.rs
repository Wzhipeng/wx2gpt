//! Task results beyond the answer text: a task's file changes (变更 /
//! diff) and the files it delivers (验收 / deliver). Both need the Mac-side
//! opt-in on the grant the task ran under, and text replies; a narrower
//! grant for the same conversation wins. Everything is checked again from
//! the saved settings right before each send, and nothing is kept on disk.

mod changes;
mod deliver;
mod export;
mod recover;

pub(super) use export::ExportDir;

use std::sync::atomic::Ordering;

use crate::codex::Connection;
use crate::platform::lock;

use super::routes::same_account;

use super::intake::Arrival;
use super::phone::{Item, Purpose, Stamp, Target, Waits};
use super::runtime::stopping;
use super::tasks::{State, Task};
use super::Gateway;

/// Clears the one-at-a-time mark however the work ends.
pub(super) struct ResultsGuard<'a>(&'a Gateway);

impl Drop for ResultsGuard<'_> {
    fn drop(&mut self) {
        self.0.results_busy.store(false, Ordering::SeqCst);
    }
}

impl Gateway {
    /// The folder paths are relative to, if this run returns results for
    /// `target`: an individually shared conversation or a project thread,
    /// opted in, with text replies, and no narrower grant for the same
    /// conversation.
    fn results_root(&self, target: &Target) -> Option<String> {
        // Any direct grant for the same conversation that does not return
        // results (including one waiting for review) wins over a project's.
        let narrower = |thread: &str| {
            self.results_off.contains(thread)
                || self.routes.iter().any(|s| {
                    s.config.thread_id.as_deref() == Some(thread)
                        && !(s.config.deliver_results && s.config.allow_text_reply)
                })
        };
        match target {
            Target::Route(alias) => {
                let slot = self.typed_slot(alias)?;
                let thread = slot.config.thread_id.as_deref()?;
                (slot.config.deliver_results && slot.config.allow_text_reply && !narrower(thread))
                    .then(|| slot.config.cwd.clone())
            }
            Target::Thread(t) => {
                let p = self.project(&t.project)?;
                (p.deliver_results
                    && self.thread_text_allowed(p, &t.thread_id)
                    && !narrower(&t.thread_id))
                .then(|| p.root.clone())
            }
            Target::Topic(_) => None,
        }
    }

    /// The last check before anything from a task's results is sent: still
    /// running, the same saved access, not paused, and the saved grant
    /// still allows results.
    fn results_gate(&self, target: &Target) -> bool {
        if stopping()
            || !self.access_current()
            || self.dispatch_paused()
            || self.access.paused()
            || self.results_root(target).is_none()
        {
            return false;
        }
        match target {
            Target::Route(alias) => self
                .slot(alias)
                .is_some_and(|s| self.access.granted(s.config.grant().for_results())),
            Target::Thread(t) => self
                .project(&t.project)
                .is_some_and(|p| self.access.granted(p.grant().for_results())),
            Target::Topic(_) => false,
        }
    }

    /// The one check before anything from a task's results leaves: the
    /// saved access, then the live Codex side (which can take a while),
    /// then the saved access once more, so a change made during the Codex
    /// lookup still stops the send.
    fn results_allowed(&self, target: &Target) -> bool {
        self.results_gate(target) && self.codex_side_same(target) && self.results_gate(target)
    }

    /// The Codex side as at the start, through the runner.
    fn codex_side_same(&self, target: &Target) -> bool {
        self.runner.same_codex_side(self, target)
    }

    /// The Codex side as at the start: the signed-in account and workspace
    /// for a single chat; the account, project and folder for a project.
    /// A fresh connection, so it reflects Codex now.
    pub(in crate::gateway) fn live_codex_side_same(&self, target: &Target) -> bool {
        let Ok(conn) = Connection::spawn(false) else {
            return false;
        };
        self.track(&conn);
        match target {
            Target::Route(alias) => self
                .slot(alias)
                .is_some_and(|s| same_account(&conn, &s.config).is_ok()),
            Target::Thread(t) => self
                .project(&t.project)
                .is_some_and(|p| self.verify_project(&conn, p).is_ok()),
            Target::Topic(_) => false,
        }
    }

    /// One results job at a time; `None` if one is running.
    pub(super) fn claim_results(&self) -> Option<ResultsGuard<'_>> {
        (!self.results_busy.swap(true, Ordering::SeqCst)).then(|| ResultsGuard(self))
    }

    /// The task a results word means, never a guess:
    /// - `n`: the number in the `任务` list still waiting on the phone (the
    ///   exact snapshot that was delivered, never a list rebuilt now);
    /// - otherwise the newest task of the conversation text goes to now,
    ///   once it has finished.
    fn results_task(&self, n: Option<usize>, a: Arrival) -> Result<Task, &'static str> {
        let now = Stamp::now();
        if let Some(n) = n {
            let mut phone = lock(&self.phone);
            if phone.menu_purpose() != Some(&Purpose::Tasks) {
                return Err(self.t(
                    "先发「任务」，再用列表里的编号。",
                    "Send tasks first, then use a number from that list.",
                ));
            }
            let id = match phone.choose(n, a, now, self.access.revision()) {
                Ok((_, Item::Task(id))) => id,
                _ => {
                    return Err(self.t(
                        "任务列表里没有这个编号，或列表已失效。",
                        "That number is not in the task list, or the list expired.",
                    ))
                }
            };
            drop(phone);
            return lock(&self.tasks)
                .get(id)
                .cloned()
                .ok_or(self.t("这个任务已不在记录里。", "That task is no longer recorded."));
        }
        let target = {
            let mut phone = lock(&self.phone);
            if matches!(phone.waits(), Some(Waits::Choice | Waits::Text)) {
                return Err(self.t(
                    "正在选择，先完成或取消。",
                    "A choice is pending; finish or cancel it first.",
                ));
            }
            phone.selection(now)
        };
        let Some(target @ (Target::Route(_) | Target::Thread(_))) = target else {
            return Err(self.t(
                "先切到一个共享会话，或发「任务」查看可用编号。",
                "Switch to a shared chat or send tasks to see the available numbers.",
            ));
        };
        let task = lock(&self.tasks)
            .list()
            .find(|t| t.target.as_ref() == Some(&target))
            .cloned()
            .ok_or(self.t(
                "没有找到这个会话的任务。",
                "No recent task in this conversation.",
            ))?;
        if !task.state.finished() {
            return Err(self.t(
                "这个会话的任务还在进行，完成后再发。",
                "This conversation's task is still running; ask again when it finishes.",
            ));
        }
        Ok(task)
    }

    /// Why a task has no results to fetch, or `None` if it may.
    fn results_unavailable(&self, task: &Task) -> Option<&'static str> {
        if task.state != State::Succeeded {
            return Some(self.t(
                "这个任务没有成功完成，没有可回传的内容。",
                "That task did not finish successfully, so there is nothing to return.",
            ));
        }
        let Some(target) = &task.target else {
            return Some(self.t("这个任务没有来源会话。", "That task has no conversation."));
        };
        if task.sent.is_none() || matches!(target, Target::Topic(_)) {
            return Some(self.t(
                "只有共享会话和项目里的任务可以回传。",
                "Only tasks in shared conversations and projects can return results.",
            ));
        }
        if self.results_root(target).is_none() || !self.results_gate(target) {
            return Some(self.t(
                "这个会话没有开启回传改动和文件。可在 Mac 的「会话」页点击回复方式开启。",
                "Returning changes and files is off for this conversation. Turn it on from its reply mode on the Mac's Conversations page.",
            ));
        }
        None
    }
}
