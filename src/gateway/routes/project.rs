//! Granted Codex projects: list, continue, create and rename conversations.
//!
//! Before every listing and every write the gateway rechecks the Codex
//! account, the project UUID, its single canonical root (overlapping no
//! other project) and the thread's scope. The project check is the last
//! Codex read before a write, so a change during slower reads is still
//! seen. Nothing is retried after an uncertain outcome.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::codex::projects::{
    self, list_projects, list_threads_window, project_thread_listed, project_thread_ok,
    read_account_tag, read_project, root_is_unique, safe_title, Resume,
};
use crate::codex::{self, CallError, Connection, TurnTracker, CALL_TIMEOUT};
use crate::gateway::config;
use crate::platform::{self, lock};

use super::existing::{lost_tracking, Queued};
use crate::gateway::copy::{Message, NotSent, Outcome, Reply, StatusOnly, Unknown};
use crate::gateway::phone::{Stamp, Target, ThreadRef, MAX_SNAPSHOT};
use crate::gateway::runtime::stopping;
use crate::gateway::tasks::{State, Via};
use crate::gateway::timing::{Follow, Seen, Step};
use crate::gateway::{Gateway, ProjectRoute, WorkGuard};

const EVENT_WAIT: Duration = Duration::from_secs(2);

impl Gateway {
    /// Rechecks the Codex account, the project and its single root, which
    /// must not equal, contain or sit inside another project's root. Only
    /// then are threads without a project ID attributable to it.
    pub(in crate::gateway) fn verify_project(
        &self,
        conn: &Connection,
        p: &ProjectRoute,
    ) -> Result<(), NotSent> {
        match read_account_tag(conn) {
            Ok(Some(tag)) if platform::ct_eq(&tag, &p.codex_account) => {}
            Ok(_) => return Err(NotSent::AccountChanged),
            Err(_) => return Err(NotSent::VerifyFailed),
        }
        let project = read_project(conn, &p.project_id).map_err(|_| NotSent::ProjectMissing)?;
        if project.single_root(&config::real_canon) != Some(p.root.as_str()) {
            return Err(NotSent::FolderChanged);
        }
        let all = list_projects(conn).map_err(|_| NotSent::ListFailed)?;
        root_is_unique(&all, &p.project_id, &p.root)
            .then_some(())
            .ok_or(NotSent::RootShared)
    }

    fn spawn_connection(&self, events: bool) -> Result<Arc<Connection>, NotSent> {
        let conn = Connection::spawn(events).map_err(|_| NotSent::CodexUnavailable)?;
        self.track(&conn);
        Ok(conn)
    }

    /// One window of the project's conversations, newest first as Codex
    /// lists them, from `from` (a cursor of an earlier window) or the
    /// start, and where the listing goes on. A status-only project shows
    /// no titles, since Codex may derive them from prompts. The project is
    /// checked after the listing, so a change while it was read discards
    /// the result.
    pub(in crate::gateway) fn load_project_window(
        &self,
        p: &ProjectRoute,
        from: Option<&str>,
    ) -> Result<(Vec<ThreadRef>, Resume), NotSent> {
        let conn = self.spawn_connection(false)?;
        let mut out = Vec::new();
        let generic = self.t("会话", "Conversation");
        let untitled = self.t("未命名", "Untitled");
        let deadline = Instant::now() + codex::LIST_WAIT;
        let resume = list_threads_window(&conn, &p.root, from, deadline, |t| {
            if project_thread_ok(t, &p.project_id, &p.root) {
                if let Some(id) = t.get("id").and_then(Value::as_str) {
                    // The narrower policy wins: an individual status-only
                    // grant for this conversation hides its title too.
                    let title = if self.thread_text_allowed(p, id) {
                        safe_title(t).unwrap_or_else(|| untitled.to_owned())
                    } else {
                        generic.to_owned()
                    };
                    out.push(ThreadRef {
                        project: p.alias.clone(),
                        thread_id: id.to_owned(),
                        title,
                    });
                }
            }
            out.len() < MAX_SNAPSHOT
        })
        .map_err(|_| NotSent::ListFailed)?;
        self.verify_project(&conn, p)?;
        let mut titles: Vec<String> = out.iter().map(|t| t.title.clone()).collect();
        projects::disambiguate(&mut titles);
        for (thread, title) in out.iter_mut().zip(titles) {
            thread.title = title;
        }
        Ok((out, resume))
    }

    /// A project grant never widens an individual grant for the same conversation.
    pub(in crate::gateway) fn thread_text_allowed(
        &self,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> bool {
        self.thread_status_only(p, thread_id).is_none()
    }

    /// Whose setting keeps answers for this conversation off the phone:
    /// the project's, or the chat's own narrower grant. `None` if answers
    /// may come back.
    pub(in crate::gateway) fn thread_status_only(
        &self,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> Option<StatusOnly> {
        if !p.allow_text_reply {
            return Some(StatusOnly::Project);
        }
        let narrower = self.status_only.contains(thread_id)
            || self
                .routes
                .iter()
                .filter(|s| s.config.thread_id.as_deref() == Some(thread_id))
                .any(|s| !s.config.allow_text_reply);
        narrower.then_some(StatusOnly::ChatInProject)
    }

    /// The thread itself: thread/read plus the local index, asked for this
    /// one ID in the project's folder. Says nothing about the project.
    fn verify_thread_scope(
        &self,
        conn: &Connection,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> Result<(), NotSent> {
        match conn.call(
            "thread/read",
            json!({ "threadId": thread_id }),
            CALL_TIMEOUT,
        ) {
            Ok(r) if projects::verify_project_thread(&r, thread_id, &p.project_id, &p.root) => {}
            _ => return Err(NotSent::NotInProject),
        }
        match project_thread_listed(conn, thread_id, &p.project_id, &p.root) {
            Ok(true) => Ok(()),
            Ok(false) => Err(NotSent::NotInProject),
            Err(_) => Err(NotSent::ListFailed),
        }
    }

    /// The thread, then the project as the last Codex read.
    fn verify_thread(
        &self,
        conn: &Connection,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> Result<(), NotSent> {
        self.verify_thread_scope(conn, p, thread_id)?;
        self.verify_project(conn, p)
    }

    /// The turns of a project conversation after a fresh check of the
    /// account, the project, its folder and the thread's membership.
    pub(in crate::gateway) fn verified_thread_turns(&self, t: &ThreadRef) -> Option<Value> {
        let p = self.project(&t.project)?.clone();
        let conn = self.spawn_connection(false).ok()?;
        self.verify_thread(&conn, &p, &t.thread_id).ok()?;
        conn.call(
            "thread/turns/list",
            codex::turns_params(&t.thread_id),
            CALL_TIMEOUT,
        )
        .ok()
    }

    /// Continues a conversation in a granted project by queueing once.
    pub(in crate::gateway) fn run_project_thread(
        &self,
        t: &ThreadRef,
        text: &str,
        context: &str,
        work: &WorkGuard,
    ) -> Outcome {
        let Some(p) = self.project(&t.project).cloned() else {
            return Outcome::NotSent(NotSent::Revoked);
        };
        let _busy = match self.claim_thread(&t.thread_id) {
            Ok(guard) => guard,
            Err(why) => return Outcome::NotSent(why),
        };
        let conn = match self.spawn_connection(false) {
            Ok(c) => c,
            Err(why) => return Outcome::NotSent(why),
        };
        if let Err(why) = self.verify_thread_scope(&conn, &p, &t.thread_id) {
            return Outcome::NotSent(why);
        }
        let label = work.label();
        self.submit_queued(
            &conn,
            &t.thread_id,
            text,
            Queued {
                label,
                grant: p.grant(),
                recheck: &|conn| self.verify_project(conn, &p),
                status_only: self.thread_status_only(&p, &t.thread_id),
                context,
            },
            work,
        )
    }

    /// Creates a durable read-only conversation in the project with `text` as
    /// its first turn, then follows that turn. The new conversation becomes
    /// the selection only if the user has not moved on (same `epoch`).
    pub(in crate::gateway) fn run_new_thread(
        self: &Arc<Self>,
        alias: &str,
        text: &str,
        context: &str,
        epoch: u64,
    ) -> (String, Outcome) {
        let fallback = format!(
            "{} · {}",
            self.project_label(alias),
            self.t("新会话", "new conversation")
        );
        let Some(p) = self.project(alias).cloned() else {
            return (fallback, Outcome::NotSent(NotSent::Revoked));
        };
        // Bound creation before thread/start: one at a time per project, and
        // within the global cap of in-flight requests.
        let mut reservation = match self.claim_thread(&format!("new:{}", p.alias)) {
            Ok(guard) => guard,
            Err(why) => return (fallback, Outcome::NotSent(why)),
        };
        let conn = match self.spawn_connection(true) {
            Ok(c) => c,
            Err(why) => return (fallback, Outcome::NotSent(why)),
        };
        if let Err(why) = self.verify_project(&conn, &p) {
            return (fallback, Outcome::NotSent(why));
        }
        if let Err(why) = self.write_gate(p.grant()) {
            return (fallback, Outcome::NotSent(why));
        }
        // Only a definite rejection means nothing was created. A lost or
        // unreadable receipt may hide a new conversation: the first message
        // is then not sent and nothing is retried.
        let started = match conn.call(
            "thread/start",
            projects::project_start_params(&p.project_id, &p.root),
            CALL_TIMEOUT,
        ) {
            Ok(r) => projects::verify_project_started(&r, &p.project_id, &p.root),
            Err(CallError::Rpc) => {
                return (fallback, Outcome::NotSent(NotSent::CreateFailed));
            }
            Err(_) => None,
        };
        let Some(thread_id) = started else {
            conn.kill();
            return (fallback, Outcome::Unknown(Unknown::CreateUnconfirmed));
        };
        if !reservation.rekey(&thread_id) {
            conn.kill();
            return (fallback, Outcome::NotSent(NotSent::CreateFailed));
        }
        let thread = ThreadRef {
            project: p.alias.clone(),
            thread_id: thread_id.clone(),
            title: self.t("新会话", "new conversation").to_owned(),
        };
        let target = Target::Thread(thread);
        let label = self.target_label(&target);
        // thread/start took a while: check the project again, then the
        // saved settings, right before the first message.
        if let Err(why) = self
            .verify_project(&conn, &p)
            .and_then(|()| self.write_gate(p.grant()))
        {
            conn.kill();
            return (label, Outcome::NotSent(why));
        }
        // From here the new conversation has a question in progress.
        let work = WorkGuard::begin(self, &target, label.clone(), Via::New);
        let params = json!({ "threadId": thread_id, "input": codex::input(text) });
        let started = conn.call("turn/start", params, CALL_TIMEOUT);
        if !matches!(started, Err(CallError::Rpc)) {
            work.accept();
        }
        let turn_id = match started {
            Ok(r) => codex::started_turn_id(&r),
            Err(CallError::Rpc) => {
                let outcome = Outcome::NotSent(NotSent::Rejected);
                work.finish(&outcome);
                return (label, outcome);
            }
            Err(_) => None,
        };
        let Some(turn_id) = turn_id else {
            conn.kill();
            let outcome = Outcome::Unknown(Unknown::NoAck);
            work.finish(&outcome);
            return (label, outcome);
        };
        println!("PROJECT_THREAD_CREATED");
        work.progress(State::Running);
        // Only say plain text continues here if the user has not moved on.
        let current = lock(&self.phone).epoch == epoch;
        let notice = Message::head(&label).line(self.t(
            "已新建只读会话，正在处理第一条。",
            "Created a read-only conversation and started your first message.",
        ));
        let notice = if current {
            notice.line(self.t(
                "之后的消息会继续发到这里。",
                "Plain text now continues here.",
            ))
        } else {
            notice
        };
        if let Some(boundary) = self.send_marked(context, &notice).filter(|_| current) {
            let idle = self.timing().idle();
            let mut phone = lock(&self.phone);
            if phone.epoch == epoch {
                phone.activate(target, thread_id.clone(), boundary, Stamp::now(), idle);
            }
        }
        let outcome = self.follow_new_turn(&conn, &thread_id, &turn_id, &label, context, &p);
        work.finish(&outcome);
        (label, outcome)
    }

    /// Follows the first turn of a conversation we created: our own child
    /// runs it, so alive and not ended means running. The answer text is
    /// only shown if the project still checks out when it arrives.
    fn follow_new_turn(
        &self,
        conn: &Connection,
        thread_id: &str,
        turn_id: &str,
        label: &str,
        context: &str,
        p: &ProjectRoute,
    ) -> Outcome {
        let mut tracker = TurnTracker::new(thread_id, turn_id);
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        loop {
            if stopping() {
                return Outcome::Unknown(Unknown::Stopping);
            }
            match follow.observe(Instant::now(), Seen::Active) {
                Step::Wait => {}
                Step::Notice => {
                    let minutes = follow.elapsed_minutes(Instant::now());
                    if !conn.is_closed() && self.write_gate(p.grant()).is_ok() {
                        self.progress_update(
                            context,
                            label,
                            self.t("等待 Codex 回复", "waiting for Codex"),
                            minutes,
                        );
                    }
                }
                Step::Lost(why) => {
                    conn.kill();
                    return lost_tracking(why);
                }
            }
            if let Some(ev) = conn.next_event(EVENT_WAIT) {
                tracker.observe(&ev);
                if let Some(end) = tracker.outcome() {
                    let reply = if !p.allow_text_reply {
                        Reply::StatusOnly(StatusOnly::Project)
                    } else if self.verify_project(conn, p).is_ok() {
                        Reply::Text
                    } else {
                        Reply::Unverified
                    };
                    return self.turn_outcome(end, reply);
                }
            }
            if conn.is_closed() {
                return Outcome::Unknown(Unknown::Disconnected);
            }
        }
    }

    /// Sets a confirmed title on a project conversation. Once, never retried.
    pub(in crate::gateway) fn rename_thread(&self, t: &ThreadRef, title: &str) -> Outcome {
        let Some(p) = self.project(&t.project).cloned() else {
            return Outcome::NotSent(NotSent::Revoked);
        };
        let _busy = match self.claim_thread(&t.thread_id) {
            Ok(guard) => guard,
            Err(why) => return Outcome::NotSent(why),
        };
        let conn = match self.spawn_connection(false) {
            Ok(c) => c,
            Err(why) => return Outcome::NotSent(why),
        };
        if let Err(why) = self
            .verify_thread(&conn, &p, &t.thread_id)
            .and_then(|()| self.write_gate(p.grant()))
        {
            return Outcome::NotSent(why);
        }
        let params = json!({ "threadId": t.thread_id, "name": title });
        match conn.call("thread/name/set", params, CALL_TIMEOUT) {
            Ok(_) => {
                println!("PROJECT_THREAD_RENAMED");
                lock(&self.phone).retitle(&t.thread_id, title);
                Outcome::Renamed
            }
            Err(CallError::Rpc) => Outcome::NotSent(NotSent::Rejected),
            Err(_) => Outcome::Unknown(Unknown::NoAck),
        }
    }
}
