//! `验收 …` / `deliver …`: an ordinary request to the selected shared
//! conversation or project thread, plus a fresh per-task folder Codex is
//! asked to save the requested files into. When the task finishes, the
//! files in that folder that pass [`super::export`]'s checks are sent,
//! each one gated again before upload and before delivery. Nothing is
//! retried; partial and unconfirmed deliveries are said plainly. The text
//! of the request is never sent anywhere else.

use std::sync::Arc;

use crate::gateway::copy::{Message, Outcome, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::phone::{Input, Plain, Stamp, Target};
use crate::gateway::ports::FileDelivery;
use crate::gateway::tasks::Via;
use crate::gateway::Gateway;
use crate::platform::lock;
use crate::wechat::{Attachment, Delivery};

use super::export::{Artifact, ExportDir, Format, Skipped, MAX_FILES};

/// What one finished delivery came to, for the closing line.
#[derive(Debug, Default, PartialEq, Eq)]
struct Tally {
    confirmed: usize,
    uncertain: usize,
    failed: usize,
    /// Access changed between upload and delivery; the rest were not sent.
    withheld: bool,
}

impl Gateway {
    pub(in crate::gateway) fn ask_for_delivery(
        self: &Arc<Self>,
        text: String,
        context: String,
        a: Arrival,
    ) {
        let target = match self.delivery_target(a) {
            Ok(target) => target,
            Err(why) => return self.say(&context, &self.not_sent(why)),
        };
        let Some(root) = self
            .results_root(&target)
            .filter(|_| self.results_gate(&target))
        else {
            return self.say(
                &context,
                &self.not_sent(self.t(
                    "这个会话没有开启回传改动和文件。可在 Mac 的「会话」页点击回复方式开启。",
                    "Returning changes and files is off for this conversation. Turn it on from its reply mode on the Mac's Conversations page.",
                )),
            );
        };
        let export = match ExportDir::create(&root) {
            Ok(export) => export,
            Err(_) => {
                return self.say(
                    &context,
                    &self.not_sent(self.t(
                        "无法在项目文件夹里准备交付目录。",
                        "Could not prepare a delivery folder in the project.",
                    )),
                )
            }
        };
        let text = format!("{text}\n\n{}", delivery_instruction(&export));
        self.dispatch_to(target, text, context, Via::Selected, Some(export));
    }

    /// The conversation plain text goes to now, if it is a shared one and
    /// nothing is pending. Never the default chat or Dot.
    fn delivery_target(&self, a: Arrival) -> Result<Target, &'static str> {
        let now = Stamp::now();
        let mut phone = lock(&self.phone);
        if phone.loading || !matches!(phone.input(a, now, self.access.revision()), Input::None) {
            return Err(self.t(
                "正在选择或填写，先完成或取消。",
                "A choice or prompt is pending; finish or cancel it first.",
            ));
        }
        match phone.plain(a, now) {
            Plain::Target(target @ (Target::Route(_) | Target::Thread(_))) => Ok(target),
            Plain::Early => Err(self.t(
                "这条早于切换生效，请重新发送。",
                "This was sent before the switch took effect; send it again.",
            )),
            Plain::Paused(_) | Plain::Ended(_) => Err(self.t(
                "转发已暂停，或上次选择已结束。",
                "Forwarding is paused, or the last selection ended.",
            )),
            _ => Err(self.t(
                "验收只用于共享会话或项目。先切到一个开启了回传的会话。",
                "Deliver works only in a shared conversation or project. Switch to one with results turned on first.",
            )),
        }
    }

    /// After the result message: the files the task saved, if it finished
    /// and results are still allowed. `export` is cleaned up when dropped.
    pub(in crate::gateway) fn deliver_exports(
        &self,
        target: &Target,
        mut export: ExportDir,
        outcome: &Outcome,
        context: &str,
    ) {
        let head = self.t("交付文件", "Delivered files");
        if !matches!(outcome, Outcome::Answer(_) | Outcome::NoAnswer) {
            return self.say(
                context,
                &Message::head(head).line(self.t(
                    "任务没有正常完成，没有发送文件。",
                    "The task did not finish normally, so no files were sent.",
                )),
            );
        }
        let allowed = || self.results_allowed(target);
        if !allowed() {
            return self.say(
                context,
                &Message::head(head).line(self.t(
                    "回传已不被允许，没有发送文件。",
                    "Results are no longer allowed, so no files were sent.",
                )),
            );
        }
        let collected = export.collect();
        let mut summary = Message::head(head).line(self.found_line(collected.files.len()));
        for line in self.skipped_lines(&collected.skipped) {
            summary = summary.line(line);
        }
        if collected.files.iter().any(|f| f.format == Format::Pdf) {
            summary = summary.line(self.t(
                "PDF 的内容无法检查凭据，请自行确认后再转发。",
                "PDF content cannot be checked for credentials; review it before passing it on.",
            ));
        }
        if export.leftovers() {
            summary = summary.line(self.t(
                "交付目录里还有未发送的项目，已留在项目的 .wx2gpt-deliver 中。",
                "Some items were not sent and remain in the project's .wx2gpt-deliver folder.",
            ));
        }
        if self.send(context, &summary) == Delivery::Failed || collected.files.is_empty() {
            return;
        }
        let tally = self.send_artifacts(context, &collected.files, &allowed);
        if let Some(line) = self.tally_line(&tally, collected.files.len()) {
            self.say(context, &Message::head(line));
        }
    }

    fn send_artifacts(
        &self,
        context: &str,
        files: &[Artifact],
        allowed: &dyn Fn() -> bool,
    ) -> Tally {
        let mut tally = Tally::default();
        let mut documents = 0;
        for file in files {
            let attachment = if file.format.is_image() {
                Attachment::load(file.format.extension(), file.bytes.clone())
            } else {
                documents += 1;
                let name = format!("wx2gpt-file-{documents}.{}", file.format.extension());
                Attachment::document(&name, file.bytes.clone())
            };
            let Ok(attachment) = attachment else {
                tally.failed += 1;
                continue;
            };
            match self.outbox.send_file(context, &attachment, allowed) {
                FileDelivery::Sent(Delivery::Confirmed) => tally.confirmed += 1,
                FileDelivery::Sent(Delivery::Uncertain) => tally.uncertain += 1,
                FileDelivery::Sent(Delivery::Failed) | FileDelivery::UploadFailed => {
                    tally.failed += 1
                }
                FileDelivery::Withheld => {
                    tally.withheld = true;
                    break;
                }
            }
        }
        tally
    }

    fn found_line(&self, n: usize) -> String {
        match (self.lang, n) {
            (PhoneLanguage::Chinese, 0) => "Codex 没有留下可以发送的文件。".to_owned(),
            (PhoneLanguage::English, 0) => "Codex left no files that can be sent.".to_owned(),
            (PhoneLanguage::Chinese, n) => format!("{n} 个文件，随后发送。"),
            (PhoneLanguage::English, 1) => "1 file follows.".to_owned(),
            (PhoneLanguage::English, n) => format!("{n} files follow."),
        }
    }

    /// One line per reason, with how many files it covers. No names.
    fn skipped_lines(&self, skipped: &[Skipped]) -> Vec<String> {
        let mut lines = Vec::new();
        let mut rest = skipped;
        while let Some(first) = rest.first() {
            let n = rest.iter().take_while(|s| *s == first).count();
            rest = &rest[n..];
            let why = match first {
                Skipped::Name => self.t(
                    "文件名或类型不支持（只收 PNG、JPEG、TXT、MD、PDF）",
                    "unsupported name or type (PNG, JPEG, TXT, MD and PDF only)",
                ),
                Skipped::Link => self.t("是链接或有多个链接", "a link or multiply linked"),
                Skipped::NotPlain => self.t("不是普通文件", "not a plain file"),
                Skipped::Stale => self.t("不是本次任务写入的", "not written by this task"),
                Skipped::Empty => self.t("是空文件", "empty"),
                Skipped::TooLarge => self.t(
                    "超过 16 MB 或总量超过 24 MB",
                    "over 16 MB, or over 24 MB in total",
                ),
                Skipped::Content => self.t("内容与类型不符", "content does not match its type"),
                Skipped::Sensitive => self.t(
                    "可能含凭据或个人路径",
                    "may contain a credential or a personal path",
                ),
                Skipped::TooMany => match self.lang {
                    PhoneLanguage::Chinese => "超过 5 个",
                    PhoneLanguage::English => "more than 5",
                },
            };
            lines.push(match self.lang {
                PhoneLanguage::Chinese => format!("未发送 {n} 个：{why}。"),
                PhoneLanguage::English => format!("Not sent ({n}): {why}."),
            });
        }
        lines
    }

    /// The closing line, unless every file was confirmed.
    fn tally_line(&self, t: &Tally, total: usize) -> Option<String> {
        if t.confirmed == total {
            return None;
        }
        let not_sent = total - t.confirmed - t.uncertain - t.failed;
        Some(match self.lang {
            PhoneLanguage::Chinese => {
                let mut s = format!("已确认 {} 个", t.confirmed);
                if t.uncertain > 0 {
                    s += &format!("，未确认送达 {} 个", t.uncertain);
                }
                if t.failed > 0 {
                    s += &format!("，失败 {} 个（未重试）", t.failed);
                }
                if t.withheld {
                    s += &format!("；权限已变化，其余 {not_sent} 个没有发送");
                }
                s + "。"
            }
            PhoneLanguage::English => {
                let mut s = format!("{} confirmed", t.confirmed);
                if t.uncertain > 0 {
                    s += &format!(", {} not confirmed by WeChat", t.uncertain);
                }
                if t.failed > 0 {
                    s += &format!(", {} failed (not retried)", t.failed);
                }
                if t.withheld {
                    s += &format!("; access changed, the other {not_sent} were not sent");
                }
                s + "."
            }
        })
    }
}

/// Appended to the request, so Codex knows where files go and what may
/// come back. The folder is the only place files are taken from.
fn delivery_instruction(export: &ExportDir) -> String {
    format!(
        "[wx2gpt delivery] When done, save only the files this request asks for \
         directly in {} (no subfolders, no links), at most {MAX_FILES}: screenshots as \
         .png or .jpg, notes as .txt or .md, reports as .pdf. Use simple names \
         (letters, digits, '.', '-', '_'). Do not put credentials, personal paths or \
         unrelated files there. Those files are sent to the user's WeChat after you \
         finish; nothing else is.",
        export.path().display()
    )
}
