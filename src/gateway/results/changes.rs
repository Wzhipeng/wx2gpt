//! `变更` / `diff` [N]: the file changes Codex reported for exactly one
//! task's turn, as a `.diff` file plus a short summary. Built from that
//! turn's completed `fileChange` items only; the working tree is never
//! read. Refused rather than cut or redacted: too large, outside the
//! project, or holding something that looks like a credential.

use std::sync::Arc;
use std::thread;

use crate::codex::changes::{self, FileStat, Kind, Patch, Refusal};
use crate::gateway::copy::{Message, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::phone::Target;
use crate::gateway::ports::FileDelivery;
use crate::gateway::tasks::Task;
use crate::gateway::Gateway;
use crate::redaction;
use crate::wechat::{Attachment, Delivery};

/// Files listed by name in the summary; the rest are only counted.
const LISTED: usize = 12;
const FILE_NAME: &str = "wx2gpt-changes.diff";

impl Gateway {
    pub(in crate::gateway) fn send_changes(
        self: &Arc<Self>,
        which: Option<usize>,
        context: String,
        a: Arrival,
    ) {
        let task = match self.results_task(which, a) {
            Ok(task) => task,
            Err(why) => return self.say(&context, &self.not_sent(why)),
        };
        if let Some(why) = self.results_unavailable(&task) {
            return self.say(&context, &self.not_sent(why).line(self.task_name(&task)));
        }
        let gateway = self.clone();
        thread::spawn(move || {
            let Some(_one) = gateway.claim_results() else {
                return gateway.say(
                    &context,
                    &gateway.not_sent(gateway.t(
                        "上一个回传还在进行，请稍后再试。",
                        "The last results request is still running; try again shortly.",
                    )),
                );
            };
            gateway.deliver_changes(&task, &context);
        });
    }

    fn deliver_changes(&self, task: &Task, context: &str) {
        let (Some(target), Some(sent)) = (&task.target, &task.sent) else {
            return;
        };
        let name = self.task_name(task);
        let refuse = |line: &str| self.say(context, &self.not_sent(line).line(name.clone()));
        let Some(root) = self.results_root(target) else {
            return refuse(self.t("回传已关闭。", "Returning results is off."));
        };
        // Fresh checks of the account, the conversation and its project.
        let turns = match target {
            Target::Route(alias) => self
                .typed_slot(alias)
                .and_then(|slot| self.verified_route_turns(&slot)),
            Target::Thread(t) => self.verified_thread_turns(t),
            Target::Topic(_) => None,
        };
        let Some(turns) = turns else {
            return refuse(self.t(
                "无法核对这个会话，没有发送。",
                "Could not check this conversation; nothing was sent.",
            ));
        };
        if self.task_thread(target) != Some(sent.thread_id.as_str()) {
            return refuse(self.t(
                "会话已变化，没有发送。",
                "The conversation changed; nothing was sent.",
            ));
        }
        let Some(turn) = changes::turn_with_client_id(&turns, &sent.client_id) else {
            return refuse(self.t(
                "在最近的记录里找不到这个任务唯一对应的已完成轮次。",
                "This task's single completed turn is not among the recent turns.",
            ));
        };
        let patch = match changes::patch_for_turn(turn, &root) {
            Ok(patch) => patch,
            Err(why) => return refuse(self.refusal_text(why)),
        };
        if redaction::personal_path(&patch.text) {
            return refuse(self.t(
                "改动里有个人目录的绝对路径，整份没有发送。",
                "The changes contain a personal absolute path, so none of them were sent.",
            ));
        }
        if redaction::secret_in_code(&patch.text) {
            return refuse(self.t(
                "改动里可能有凭据，整份没有发送。",
                "The changes may contain a credential, so none of them were sent.",
            ));
        }
        let Ok(file) = Attachment::document(FILE_NAME, patch.text.clone().into_bytes()) else {
            return refuse(self.t(
                "改动无法打包，没有发送。",
                "The changes could not be packaged; nothing was sent.",
            ));
        };
        let allowed = || self.results_allowed(target);
        if !allowed() {
            return refuse(self.t(
                "回传已不被允许，没有发送。",
                "Results are no longer allowed; nothing was sent.",
            ));
        }
        if self.send(context, &self.changes_summary(&name, &patch)) == Delivery::Failed {
            return;
        }
        let line = match self.outbox.send_file(context, &file, &allowed) {
            FileDelivery::Sent(Delivery::Confirmed) => return,
            FileDelivery::Sent(Delivery::Uncertain) => self.t(
                "附件已发出，但微信没有确认送达。",
                "The file was sent, but WeChat did not confirm delivery.",
            ),
            FileDelivery::Sent(Delivery::Failed) | FileDelivery::UploadFailed => self.t(
                "附件没有送达，未重试。",
                "The file was not delivered; not retried.",
            ),
            FileDelivery::Withheld => self.t(
                "上传后权限已变化，附件没有发送。",
                "Access changed after the upload, so the file was not sent.",
            ),
        };
        self.say(context, &Message::head(line));
    }

    /// The conversation a target names now, to compare with the task's.
    pub(super) fn task_thread<'a>(&'a self, target: &'a Target) -> Option<&'a str> {
        match target {
            Target::Route(alias) => self
                .routes
                .iter()
                .find(|s| &s.config.alias == alias)
                .and_then(|s| s.config.thread_id.as_deref()),
            Target::Thread(t) => Some(t.thread_id.as_str()),
            Target::Topic(_) => None,
        }
    }

    fn refusal_text(&self, why: Refusal) -> &'static str {
        match why {
            Refusal::Empty => self.t(
                "Codex 没有报告这个任务的文件改动。命令行修改和二进制文件不在其中。",
                "Codex reported no file changes for this task. Edits made by shell commands and binary files are not covered.",
            ),
            Refusal::OutsideProject => self.t(
                "有改动在项目文件夹之外，整份没有发送。",
                "Some changes are outside the project folder, so none were sent.",
            ),
            Refusal::Unreadable => self.t(
                "Codex 的改动记录格式无法确认，没有发送。",
                "Codex's change record could not be read reliably; nothing was sent.",
            ),
            Refusal::TooLarge => self.t(
                "改动超过 1 MB 或 200 个文件，没有发送，也不会截断。",
                "The changes exceed 1 MB or 200 files; nothing was sent and nothing is cut.",
            ),
            Refusal::SensitiveFile => self.t(
                "改动包含 .env 或私钥一类的凭据文件，整份没有发送。",
                "The changes touch a credentials file such as .env or a private key, so none were sent.",
            ),
        }
    }

    /// "商城 · 支付异常　改动", counts, the first files, and what is covered.
    fn changes_summary(&self, name: &str, patch: &Patch) -> Message {
        let added: usize = patch.files.iter().map(|f| f.added).sum();
        let removed: usize = patch.files.iter().map(|f| f.removed).sum();
        let n = patch.files.len();
        let mut list: Vec<String> = patch
            .files
            .iter()
            .take(LISTED)
            .map(|f| self.file_line(f))
            .collect();
        if n > LISTED {
            list.push(match self.lang {
                PhoneLanguage::Chinese => format!("另有 {} 个文件，见附件。", n - LISTED),
                PhoneLanguage::English => format!("{} more files in the attachment.", n - LISTED),
            });
        }
        let mut msg = Message::status(self.lang, name, self.t("改动", "changes"))
            .line(match self.lang {
                PhoneLanguage::Chinese => format!("{n} 个文件：+{added} −{removed}"),
                PhoneLanguage::English => format!("{n} files: +{added} −{removed}"),
            })
            .section(list.join("\n"));
        if patch.partial {
            msg = msg.line(self.t(
                "有些改动没有完成，附件只含已完成的部分。",
                "Some changes did not complete; the file has only the completed ones.",
            ));
        }
        msg.section(self.t(
            "只含 Codex 报告的这一轮文件改动；命令行修改和二进制文件不包括。",
            "Only the file changes Codex reported for this turn; shell edits and binary files are not included.",
        ))
        .next(match self.lang {
            PhoneLanguage::Chinese => format!("随后发送 {FILE_NAME}。"),
            PhoneLanguage::English => format!("{FILE_NAME} follows."),
        })
    }

    fn file_line(&self, f: &FileStat) -> String {
        let counts = format!("+{} −{}", f.added, f.removed);
        match (&f.kind, self.lang) {
            (Kind::Add, PhoneLanguage::Chinese) => format!("新增 {} ({counts})", f.path),
            (Kind::Add, PhoneLanguage::English) => format!("added {} ({counts})", f.path),
            (Kind::Delete, PhoneLanguage::Chinese) => format!("删除 {} ({counts})", f.path),
            (Kind::Delete, PhoneLanguage::English) => format!("deleted {} ({counts})", f.path),
            (Kind::Update, PhoneLanguage::Chinese) => format!("修改 {} ({counts})", f.path),
            (Kind::Update, PhoneLanguage::English) => format!("changed {} ({counts})", f.path),
            (Kind::Move { to }, PhoneLanguage::Chinese) => {
                format!("移动 {} → {to} ({counts})", f.path)
            }
            (Kind::Move { to }, PhoneLanguage::English) => {
                format!("moved {} → {to} ({counts})", f.path)
            }
        }
    }

    /// "「支付异常」的任务（14:02）": which task this is about.
    pub(super) fn task_name(&self, task: &Task) -> String {
        let label = task
            .target
            .as_ref()
            .filter(|t| self.still_granted(t))
            .map(|_| task.label.clone())
            .unwrap_or_else(|| self.t("已结束的会话", "an ended conversation").to_owned());
        let time = crate::platform::local_time::LocalTime::at(task.submitted)
            .map(|t| format!("{:02}:{:02}", t.minute / 60, t.minute % 60))
            .unwrap_or_default();
        match self.lang {
            PhoneLanguage::Chinese => format!("任务：{label} {time}").trim_end().to_owned(),
            PhoneLanguage::English => format!("Task: {label} {time}").trim_end().to_owned(),
        }
    }
}
