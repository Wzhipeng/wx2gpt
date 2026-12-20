//! Granted Codex projects: list, continue, create and rename conversations.
//!
//! Before every listing and every write the gateway rechecks the Codex
//! account, the project UUID, its single canonical root and the thread's
//! scope. Nothing is retried after an uncertain outcome.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::codex::projects::{
    self, list_projects, list_threads_in, project_thread_ok, read_account_tag, read_project,
    root_is_unique, safe_title,
};
use crate::codex::{self, CallError, Connection, TurnEnd, TurnTracker, CALL_TIMEOUT};
use crate::gateway::config;
use crate::platform::{self, lock};

use crate::gateway::phone::{Stamp, Target, ThreadRef, MAX_SNAPSHOT};
use crate::gateway::runtime::stopping;
use crate::gateway::timing::{Follow, Seen, Step};
use crate::gateway::{Gateway, ProjectRoute, WorkGuard};

const EVENT_WAIT: Duration = Duration::from_secs(2);

impl Gateway {
    pub(in crate::gateway) fn thread_label(&self, t: &ThreadRef) -> String {
        format!("[{} · {}]", t.project, t.title)
    }

    /// Rechecks the Codex account, the project and its single root. Returns
    /// whether legacy threads without a project ID may be addressed.
    fn verify_project(&self, conn: &Connection, p: &ProjectRoute) -> Result<bool, &'static str> {
        match read_account_tag(conn) {
            Ok(Some(tag)) if platform::ct_eq(&tag, &p.codex_account) => {}
            Ok(_) => {
                return Err(self.t(
                    "本机 Codex 账号或工作区已变化，项目授权已停用；未发送任何内容。",
                    "the Codex account or workspace changed; the project grant is paused and nothing was sent.",
                ))
            }
            Err(_) => {
                return Err(self.t(
                    "无法确认 Codex 账号；未发送任何内容。",
                    "could not confirm the Codex account; nothing was sent.",
                ))
            }
        }
        let project = read_project(conn, &p.project_id).map_err(|_| {
            self.t(
                "项目已不存在或无法读取；未发送任何内容。",
                "the project is missing or unreadable; nothing was sent.",
            )
        })?;
        if project.single_root(&config::real_canon) != Some(p.root.as_str()) {
            return Err(self.t(
                "项目目录已变化；请在 Mac 上重新授权。未发送任何内容。",
                "the project folder changed; grant it again on the Mac. Nothing was sent.",
            ));
        }
        let all = list_projects(conn).map_err(|_| {
            self.t(
                "无法读取项目列表；未发送任何内容。",
                "could not read the project list; nothing was sent.",
            )
        })?;
        Ok(root_is_unique(&all, &p.project_id, &p.root))
    }

    fn spawn_connection(&self, events: bool) -> Result<Arc<Connection>, &'static str> {
        let conn = Connection::spawn(events).map_err(|_| {
            self.t(
                "Codex 不可用；未发送任何内容。",
                "Codex is unavailable; nothing was sent.",
            )
        })?;
        self.track(&conn);
        Ok(conn)
    }

    /// The project's current conversations, newest first as Codex lists them.
    pub(in crate::gateway) fn load_project_threads(
        &self,
        p: &ProjectRoute,
    ) -> Result<Vec<ThreadRef>, &'static str> {
        let conn = self.spawn_connection(false)?;
        let legacy_ok = self.verify_project(&conn, p)?;
        let mut out = Vec::new();
        let untitled = self.t("（未命名）", "(untitled)");
        list_threads_in(&conn, &p.root, |t| {
            if project_thread_ok(t, &p.project_id, &p.root, legacy_ok) {
                if let Some(id) = t.get("id").and_then(Value::as_str) {
                    out.push(ThreadRef {
                        project: p.alias.clone(),
                        thread_id: id.to_owned(),
                        title: safe_title(t).unwrap_or_else(|| untitled.to_owned()),
                    });
                }
            }
            out.len() < MAX_SNAPSHOT
        })
        .map_err(|_| {
            self.t(
                "无法读取会话列表。",
                "could not list the project's conversations.",
            )
        })?;
        let mut titles: Vec<String> = out.iter().map(|t| t.title.clone()).collect();
        projects::disambiguate(&mut titles);
        for (thread, title) in out.iter_mut().zip(titles) {
            thread.title = title;
        }
        Ok(out)
    }

    /// A project grant never widens an individual grant for the same conversation.
    pub(in crate::gateway) fn thread_text_allowed(
        &self,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> bool {
        p.allow_text_reply
            && self
                .routes
                .iter()
                .filter(|s| s.config.thread_id.as_deref() == Some(thread_id))
                .all(|s| s.config.allow_text_reply)
    }

    /// Thread-level recheck: thread/read plus the exact folder listing.
    fn verify_thread(
        &self,
        conn: &Connection,
        p: &ProjectRoute,
        thread_id: &str,
    ) -> Result<(), &'static str> {
        let legacy_ok = self.verify_project(conn, p)?;
        let refused = self.t(
            "会话已不在该项目或已归档；未发送任何内容。",
            "the conversation is no longer in this project or was archived; nothing was sent.",
        );
        match conn.call(
            "thread/read",
            json!({ "threadId": thread_id }),
            CALL_TIMEOUT,
        ) {
            Ok(r)
                if projects::verify_project_thread(
                    &r,
                    thread_id,
                    &p.project_id,
                    &p.root,
                    legacy_ok,
                ) => {}
            _ => return Err(refused),
        }
        let mut listed = false;
        list_threads_in(conn, &p.root, |t| {
            if t.get("id").and_then(Value::as_str) == Some(thread_id) {
                listed = project_thread_ok(t, &p.project_id, &p.root, legacy_ok);
                return false;
            }
            true
        })
        .map_err(|_| refused)?;
        listed.then_some(()).ok_or(refused)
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
    ) -> String {
        let Some(p) = self.project(&t.project).cloned() else {
            return self
                .t("项目授权已撤销。", "the project grant was revoked.")
                .into();
        };
        let _busy = match self.claim_thread(&t.thread_id) {
            Ok(guard) => guard,
            Err(msg) => return msg.into(),
        };
        let conn = match self.spawn_connection(false) {
            Ok(c) => c,
            Err(msg) => return msg.into(),
        };
        if let Err(msg) = self.verify_thread(&conn, &p, &t.thread_id) {
            return msg.into();
        }
        let allow = self.thread_text_allowed(&p, &t.thread_id);
        self.submit_queued(
            &conn,
            &t.thread_id,
            text,
            (&self.thread_label(t), allow),
            context,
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
    ) -> String {
        let Some(p) = self.project(alias).cloned() else {
            return self
                .t("项目授权已撤销。", "the project grant was revoked.")
                .into();
        };
        // Bound creation before thread/start: one at a time per project, and
        // within the global cap of in-flight requests.
        let mut reservation = match self.claim_thread(&format!("new:{}", p.alias)) {
            Ok(guard) => guard,
            Err(msg) => return msg.into(),
        };
        let conn = match self.spawn_connection(true) {
            Ok(c) => c,
            Err(msg) => return msg.into(),
        };
        if let Err(msg) = self.verify_project(&conn, &p) {
            return msg.into();
        }
        if stopping() {
            return "stopped before submission.".into();
        }
        let started = conn.call(
            "thread/start",
            projects::project_start_params(&p.project_id, &p.root),
            CALL_TIMEOUT,
        );
        let thread_id = match started {
            Ok(r) => match projects::verify_project_started(&r, &p.project_id, &p.root) {
                Some(id) => id,
                None => {
                    conn.kill();
                    return self
                        .t(
                            "新会话未通过校验，已停止；未发送消息。",
                            "the new conversation failed verification; nothing was sent.",
                        )
                        .into();
                }
            },
            Err(_) => {
                conn.kill();
                return self
                    .t(
                        "无法新建会话；未发送消息。",
                        "the conversation could not be created; nothing was sent.",
                    )
                    .into();
            }
        };
        if !reservation.rekey(&thread_id) {
            conn.kill();
            return self
                .t(
                    "新会话 ID 冲突，已停止；未发送消息。",
                    "the new conversation ID is already in use; nothing was sent.",
                )
                .into();
        }
        if stopping() {
            return "stopped before submission.".into();
        }
        // From here the new conversation has a question in progress.
        let work = WorkGuard::begin(self, thread_id.clone());
        let params = json!({ "threadId": thread_id, "input": codex::input(text) });
        let started = conn.call("turn/start", params, CALL_TIMEOUT);
        if !matches!(started, Err(CallError::Rpc)) {
            work.accept();
        }
        let turn_id = match started {
            Ok(r) => match codex::started_turn_id(&r) {
                Some(t) => t,
                None => {
                    conn.kill();
                    return "turn start was not confirmed. Not retried; check Codex.".into();
                }
            },
            Err(CallError::Rpc) => return "Codex rejected the turn.".into(),
            Err(_) => {
                conn.kill();
                return "turn start status unknown. Not retried; check Codex.".into();
            }
        };
        println!("PROJECT_THREAD_CREATED");
        let thread = ThreadRef {
            project: p.alias.clone(),
            thread_id: thread_id.clone(),
            title: self.t("新会话", "new conversation").to_owned(),
        };
        let delivery = self.reply(
            context,
            &format!(
                "{} {}",
                self.thread_label(&thread),
                self.t(
                    "已新建会话（只读、不需要审批），并开始处理第一条消息。之后的纯文本会继续发到这里。",
                    "created a new read-only conversation and started your first message. Plain text now continues here.",
                )
            ),
        );
        if delivery == crate::wechat::Delivery::Confirmed {
            let idle = self.timing().idle();
            let mut phone = lock(&self.phone);
            if phone.epoch == epoch {
                phone.select(
                    Target::Thread(thread.clone()),
                    thread_id.clone(),
                    Stamp::now(),
                    idle,
                );
            }
        }
        let allow = p.allow_text_reply;
        let label = self.thread_label(&thread);
        let mut tracker = TurnTracker::new(&thread_id, &turn_id);
        // Our own child runs this turn: alive and not ended means running.
        let mut follow = Follow::new(Instant::now(), self.timing().notice());
        loop {
            if stopping() {
                return "stopped following.".into();
            }
            match follow.observe(Instant::now(), Seen::Active) {
                Step::Wait => {}
                Step::Notice => {
                    let minutes = follow.elapsed_minutes(Instant::now());
                    self.say(context, &self.still_working(&label, minutes));
                }
                Step::Lost(why) => {
                    conn.kill();
                    return self.lost_tracking(why);
                }
            }
            if let Some(ev) = conn.next_event(EVENT_WAIT) {
                tracker.observe(&ev);
                match tracker.outcome() {
                    None => continue,
                    Some(TurnEnd::Completed(Some(answer))) => {
                        return self.completion_with(allow, &answer)
                    }
                    Some(TurnEnd::Completed(None)) => {
                        return "completed, but no final answer was reported.".into()
                    }
                    Some(TurnEnd::Ambiguous) => {
                        return "completed with an ambiguous final answer.".into()
                    }
                    Some(TurnEnd::Interrupted) => return "stopped.".into(),
                    Some(TurnEnd::Failed) => return "the turn failed.".into(),
                }
            }
            if conn.is_closed() {
                return self
                    .t(
                        "Codex 会话已关闭，无法继续跟踪，结果未知。不会重试，请在 Codex 中查看。",
                        "the Codex session closed; tracking stopped and the result is unknown. Not retried; check Codex.",
                    )
                    .into();
            }
        }
    }

    /// Sets a confirmed title on a project conversation. Once, never retried.
    pub(in crate::gateway) fn rename_thread(&self, t: &ThreadRef, title: &str) -> String {
        let Some(p) = self.project(&t.project).cloned() else {
            return self
                .t("项目授权已撤销。", "the project grant was revoked.")
                .into();
        };
        let _busy = match self.claim_thread(&t.thread_id) {
            Ok(guard) => guard,
            Err(msg) => return msg.into(),
        };
        let conn = match self.spawn_connection(false) {
            Ok(c) => c,
            Err(msg) => return msg.into(),
        };
        if let Err(msg) = self.verify_thread(&conn, &p, &t.thread_id) {
            return msg.into();
        }
        if stopping() {
            return "stopped before submission.".into();
        }
        let params = json!({ "threadId": t.thread_id, "name": title });
        match conn.call("thread/name/set", params, CALL_TIMEOUT) {
            Ok(_) => {
                println!("PROJECT_THREAD_RENAMED");
                let mut phone = lock(&self.phone);
                if let Some(sel) = &mut phone.selection {
                    if let Target::Thread(sel) = &mut sel.target {
                        if sel.thread_id == t.thread_id {
                            sel.title = title.to_owned();
                        }
                    }
                }
                self.t("已改名。", "renamed.").into()
            }
            Err(CallError::Rpc) => self
                .t("Codex 拒绝了改名。", "Codex rejected the rename.")
                .into(),
            Err(_) => self
                .t(
                    "改名结果未知，未重试；请在 Codex 中查看。",
                    "rename status unknown. Not retried; check Codex.",
                )
                .into(),
        }
    }
}
