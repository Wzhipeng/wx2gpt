//! Owner-created shortcuts and wall-clock schedules. Never parse generated
//! text, transcripts or notice content as a gateway command.
mod attachment;
pub(super) mod inbox;
mod review;
mod samples;
mod schedule;
mod voice;

use super::{
    copy::Message,
    intake::{Arrival, Boundary},
    phone::{Plain, Stamp, Target, Waits},
    storage::Destination,
    tasks::Via,
    Gateway,
};
use crate::platform::{self, local_time::LocalTime, lock};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;

const FILE: &str = "shortcuts.json";
const LIMIT: usize = 12;
const TTL: Duration = Duration::from_secs(120);

#[derive(Clone, Serialize, Deserialize)]
struct Shortcut {
    name: String,
    destination: Destination,
    generation: u64,
    prompt: String,
    minute: Option<u32>,
    last_day: i64,
}
struct Pending<T> {
    data: T,
    code: String,
    after: Boundary,
    created: Stamp,
}
impl<T> Pending<T> {
    fn accepts(&self, code: &str, a: Arrival) -> bool {
        self.created.fresh(TTL, Stamp::now())
            && self.after.admits(a)
            && self.code.eq_ignore_ascii_case(code)
    }
}
#[derive(Default)]
pub(super) struct Actions {
    saved: Vec<Shortcut>,
    scheduled_check: Option<schedule::Check>,
    proposal: Option<Pending<Shortcut>>,
    voice: Option<voice::VoicePreview>,
    attachment: attachment::Attachment,
    alerts: Vec<Pending<String>>,
    checked: Option<(i64, u32)>,
}

fn split(text: &str) -> (&str, &str) {
    let text = text.trim();
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(key, rest)| (key, rest.trim()))
}
fn name_ok(name: &str) -> bool {
    super::config::valid_label(name)
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-'))
}

impl Gateway {
    pub(super) fn restore_actions(&self) {
        let Some(store) = &self.storage else { return };
        if let Ok(Some(mut rows)) = store.read::<Vec<Shortcut>>(FILE) {
            let view = self.access.view();
            rows.retain(|row| {
                store.stamp(&row.destination.target()) == Some(row.generation)
                    && self.granted_in(&*view, &row.destination.target())
            });
            lock(&self.actions).saved = rows;
        }
    }

    pub(super) fn expire_actions(&self) {
        let mut actions = lock(&self.actions);
        let now = Stamp::now();
        if actions
            .proposal
            .as_ref()
            .is_some_and(|p| !p.created.fresh(TTL, now))
        {
            actions.proposal = None
        }
        if actions
            .voice
            .as_ref()
            .is_some_and(|p| !p.created.fresh(TTL, now))
        {
            actions.voice = None
        }
        actions.attachment.expire(now);
        actions.alerts.retain(|p| p.created.fresh(TTL, now));
    }

    pub(super) fn cancel_actions(&self) -> bool {
        let mut actions = lock(&self.actions);
        let pending = actions.scheduled_check.take().is_some()
            || actions.proposal.is_some()
            || actions.voice.is_some()
            || !matches!(actions.attachment, attachment::Attachment::Empty)
            || !actions.alerts.is_empty();
        actions.proposal = None;
        actions.voice = None;
        actions.attachment = attachment::Attachment::Empty;
        actions.alerts.clear();
        pending
    }

    fn current_chat(&self, a: Arrival) -> Option<Target> {
        let mut phone = lock(&self.phone);
        if phone.loading || matches!(phone.waits(), Some(Waits::Choice | Waits::Text)) {
            return None;
        }
        match phone.plain(a, Stamp::now()) {
            Plain::Target(t @ (Target::Route(_) | Target::Thread(_))) => Some(t),
            Plain::Default => self.default_alias.clone().map(Target::Route),
            _ => None,
        }
    }
    fn unavailable(&self, ctx: &str) {
        self.say(
            ctx,
            &self.not_sent(self.t(
                "操作已失效。请检查会话后重试。",
                "This action expired. Check the chat and try again.",
            )),
        )
    }

    pub(super) fn action_command(self: &Arc<Self>, raw: &str, ctx: &str, a: Arrival) -> bool {
        let (key, args) = split(raw);
        let key = if args.is_empty() {
            super::phone::bare(key)
        } else {
            key
        };
        let key = key.to_ascii_lowercase();
        let key = key.as_str();
        if matches!(key, "定时测试" | "test-schedule") && args.is_empty() {
            self.schedule_check(ctx, a);
            return true;
        }
        if matches!(key, "测试文件" | "sample-file") {
            self.sample_file(args, ctx);
            return true;
        }
        if matches!(key, "测试图片" | "sample-image") && args.is_empty() {
            self.sample_image(ctx);
            return true;
        }
        if key == "分析" && args.is_empty() {
            self.ask_attachment("", ctx, a);
            return true;
        }
        // Reserve old confirmation-code syntax without swallowing an ordinary
        // request such as "analyze the first page".
        if key == "analyze" && !args.is_empty() {
            let first = split(args).0;
            if first.len() != 6
                || !super::phone::code_like(first)
                || !first.bytes().any(|c| c.is_ascii_digit())
            {
                return false;
            }
        }
        if matches!(key, "investigate" | "排查")
            && !args.is_empty()
            && !super::phone::code_like(split(args).0)
            && lock(&self.actions).alerts.is_empty()
        {
            return false;
        }
        // A pasted confirmation without a separator must not fall into a tools chat.
        if [
            "发送语音",
            "save-task",
            "send-voice",
            "保存任务",
            "运行快捷",
            "删除快捷",
            "分析附件",
            "run-task",
            "remove-task",
        ]
        .iter()
        .any(|p| key.starts_with(p) && key != *p)
        {
            self.unavailable(ctx);
            return true;
        }
        if matches!(key, "快捷" | "shortcuts" | "定时任务" | "schedules") && args.is_empty() {
            self.list_actions(ctx);
            return true;
        }
        if !matches!(
            key,
            "添加快捷"
                | "shortcut"
                | "每天"
                | "daily"
                | "保存任务"
                | "save-task"
                | "运行快捷"
                | "run-task"
                | "删除快捷"
                | "remove-task"
                | "发送语音"
                | "send-voice"
                | "分析附件"
                | "analyze"
                | "排查"
                | "investigate"
        ) {
            return false;
        }
        if self.dispatch_paused() || self.access.paused() {
            self.say(
                ctx,
                &self.not_sent(self.t("转发已暂停。", "Forwarding paused.")),
            );
            return true;
        }
        match key {
            "添加快捷" | "shortcut" => self.propose(args, None, ctx, a),
            "每天" | "daily" => {
                let (clock, rest) = split(args);
                if let Some(minute) = schedule::parse_time(clock) {
                    self.propose(rest, Some(minute), ctx, a)
                } else {
                    self.list_actions(ctx)
                }
            }
            "保存任务" | "save-task" => self.save_proposal(args, ctx, a),
            "删除快捷" | "remove-task" => self.remove_shortcut(args, ctx),
            "运行快捷" | "run-task" => {
                let row = lock(&self.actions)
                    .saved
                    .iter()
                    .find(|s| s.name == args)
                    .cloned();
                if let Some(row) = row {
                    let target = row.destination.target();
                    if self.still_granted(&target) {
                        self.deliver_to(target, row.prompt, ctx.to_owned(), Via::Shortcut);
                        return true;
                    }
                }
                self.unavailable(ctx)
            }
            _ => self.review_command(key, args, ctx, a),
        }
        true
    }

    fn list_actions(&self, ctx: &str) {
        let actions = lock(&self.actions);
        let view = self.access.view();
        let mut rows = Vec::new();
        for item in &actions.saved {
            let target = item.destination.target();
            if !self.granted_in(&*view, &target) {
                continue;
            }
            let time = item
                .minute
                .map(|m| format!(" · {} {:02}:{:02}", self.t("每天", "daily"), m / 60, m % 60))
                .unwrap_or_default();
            rows.push(format!(
                "{} · {}{}",
                item.name,
                self.target_label(&target),
                time
            ));
        }
        drop(actions);
        let mut message = Message::head(self.t("快捷任务", "Shortcuts")).section(rows.join("\n"));
        if !self.schedule_enabled() {
            message = message.line(self.t(
                "定时运行已关闭。请在 Mac 设置中开启。",
                "Daily tasks are off. Enable them in Settings on your Mac.",
            ))
        }
        let examples = self.t(
            "添加快捷 巡检 检查最近的报错\n每天 09:00 日报 汇总昨天的工作",
            "shortcut review Check recent errors\ndaily 09:00 report Summarize yesterday’s work",
        );
        let next = self.t(
            "运行快捷 巡检　·　删除快捷 巡检",
            "run-task review · remove-task review",
        );
        self.say(ctx, &message.section(examples).next(next))
    }

    fn propose(&self, args: &str, minute: Option<u32>, ctx: &str, a: Arrival) {
        lock(&self.actions).proposal = None;
        let (name, prompt) = split(args);
        if !name_ok(name)
            || prompt.is_empty()
            || prompt.chars().count() > 500
            || prompt.chars().any(char::is_control)
            || crate::redaction::reply(prompt) != prompt
            || crate::redaction::secret_in_code(prompt)
        {
            let tip = self.t(
                "用法见「快捷」。名称限 16 字，内容限单行 500 字，不能带密钥。",
                "Send shortcuts for examples. Use a short name and one line up to 500 characters without secrets.",
            );
            return self.say(ctx, &self.not_sent(tip));
        }
        let Some(target) = self.current_chat(a).filter(|t| self.still_granted(t)) else {
            return self.unavailable(ctx);
        };
        let Some(generation) = self.storage.as_ref().and_then(|s| s.stamp(&target)) else {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "请在 Mac 版 wx2gpt 中重新连接。",
                    "Reconnect in the Mac app.",
                )),
            );
        };
        if minute.is_some() && !self.access.schedules_enabled() {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "先在 Mac 设置里打开「定时任务」。",
                    "Enable Daily tasks in Settings first.",
                )),
            );
        }
        if minute.is_some()
            && matches!(&target,Target::Route(a) if self.slot(a).is_none_or(|s|s.config.thread_id.is_none()))
        {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "先切到一个已授权的项目会话，再设置定时任务。",
                    "Switch to a shared Codex conversation before scheduling.",
                )),
            );
        }
        let Some(now) = LocalTime::now() else {
            return self.unavailable(ctx);
        };
        let Some(destination) = Destination::of(&target) else {
            return self.unavailable(ctx);
        };
        let Ok(code) = platform::approval_code() else {
            return self.unavailable(ctx);
        };
        let at = if let Some(m) = minute {
            format!(
                "{} {:02}:{:02} · {}",
                self.t("每天", "Daily"),
                m / 60,
                m % 60,
                self.t(
                    "自动执行，可能修改文件",
                    "Runs unattended and may modify files"
                )
            )
        } else {
            self.t("手动运行", "Manual").to_owned()
        };
        let label = match &target {
            Target::Route(alias) if self.slot(alias).is_some_and(|s| s.config.tools.is_some()) => {
                let tools = self.slot(alias).and_then(|s| s.config.tools);
                format!(
                    "{} · {}",
                    self.target_label(&target),
                    self.managed_kind(tools)
                )
            }
            _ => self.target_label(&target),
        };
        let msg = Message::head(format!("{name} · {label}"))
            .line(at)
            .section(prompt)
            .line(self.t(
                "指令将加密保存在 Mac。",
                "The command will be encrypted on this Mac.",
            ))
            .next(format!(
                "{} {code}",
                self.t(
                    "2 分钟内回复　保存任务",
                    "Reply within 2 min with save-task"
                )
            ));
        if let Some(after) = self.send_marked(ctx, &msg) {
            let data = Shortcut {
                name: name.into(),
                destination,
                generation,
                prompt: prompt.into(),
                minute,
                last_day: now.day - 1,
            };
            lock(&self.actions).proposal = Some(Pending {
                code,
                data,
                after,
                created: Stamp::now(),
            });
        }
    }

    fn save_proposal(&self, code: &str, ctx: &str, a: Arrival) {
        let proposal = lock(&self.actions).proposal.take();
        let Some(mut row) = proposal.filter(|v| v.accepts(code, a)).map(|v| v.data) else {
            return self.unavailable(ctx);
        };
        let target = row.destination.target();
        if !self.still_granted(&target) || self.current_chat(a) != Some(target) {
            return self.unavailable(ctx);
        }
        if let Some(minute) = row.minute {
            if !self.schedule_enabled() {
                return self.unavailable(ctx);
            }
            let Some(now) = LocalTime::now() else {
                return self.unavailable(ctx);
            };
            row.last_day = if now.minute >= minute {
                now.day
            } else {
                now.day - 1
            };
        }
        let mut saved = lock(&self.actions).saved.clone();
        if saved.len() >= LIMIT
            || saved.iter().any(|item| {
                item.name == row.name || (row.minute.is_some() && item.minute == row.minute)
            })
        {
            return self.say(
                ctx,
                &self.not_sent(self.t(
                    "最多 12 个任务，名称和定时时间不能重复。",
                    "Use unique names and daily times, up to 12 tasks.",
                )),
            );
        }
        let name = row.name.clone();
        saved.push(row);
        if self.replace_actions(saved) {
            self.say(
                ctx,
                &Message::head(format!("{} · {name}", self.t("已保存", "Saved")))
                    .next(format!("{} {name}", self.t("运行快捷", "run-task"))),
            )
        } else {
            self.unavailable(ctx)
        }
    }

    fn remove_shortcut(&self, name: &str, ctx: &str) {
        let mut rows = lock(&self.actions).saved.clone();
        let size = rows.len();
        rows.retain(|item| item.name != name);
        if size > rows.len() && self.replace_actions(rows) {
            self.say(
                ctx,
                &Message::head(self.t("已删除快捷任务", "Shortcut removed")),
            )
        } else {
            self.unavailable(ctx)
        }
    }

    // The dispatcher is the sole writer. Commit before acknowledging or executing.
    fn replace_actions(&self, rows: Vec<Shortcut>) -> bool {
        if self
            .storage
            .as_ref()
            .is_none_or(|s| s.save(FILE, &rows).is_err())
        {
            return false;
        }
        lock(&self.actions).saved = rows;
        true
    }
}
