//! Codex requests per destination: existing desktop conversations (queued),
//! the managed read-only chat, and conversations in granted projects.

mod existing;
pub(in crate::gateway) use existing::same_account;
mod managed;
mod project;
mod search;

use std::sync::Arc;

use super::config::RouteMode;
use super::copy::{NotSent, Outcome};
use super::phone::Target;
use super::ports::{Job, Runner};
use super::{Gateway, WorkGuard};

#[cfg(test)]
pub(super) use managed::{check_control, ControlError};

/// Runs requests in Codex for the configured routes and granted projects.
pub(super) struct CodexRunner;

impl Runner for CodexRunner {
    fn run(&self, gateway: &Arc<Gateway>, job: &Job, work: &WorkGuard) -> Outcome {
        match &job.target {
            Target::Route(alias) => match gateway.slot(alias) {
                Some(slot) => match slot.config.mode {
                    RouteMode::Existing => {
                        gateway.run_existing(&slot, &job.text, &job.context, work)
                    }
                    RouteMode::Managed => gateway.run_managed(&slot, &job.text, &job.context, work),
                },
                None => Outcome::NotSent(NotSent::Revoked),
            },
            Target::Thread(t) => gateway.run_project_thread(t, &job.text, &job.context, work),
            // Dot follow-ups never reach Codex.
            Target::Topic(_) => Outcome::NotSent(NotSent::LocalError),
        }
    }

    fn same_codex_side(&self, gateway: &Gateway, target: &Target) -> bool {
        gateway.live_codex_side_same(target)
    }
}
