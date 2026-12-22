//! How a request to Codex ended, and its phone text. Routes return an
//! [`Outcome`]; only this module turns it into words.

use super::{answer_body, Message, PhoneLanguage, Source};

/// Why a request was not sent. Nothing reached Codex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum NotSent {
    /// The conversation already has a request in progress.
    Busy,
    TooMany,
    QueueFull,
    FileRead,
    FileTooLarge,
    FileStage,
    CodexUnavailable,
    Revoked,
    AccountChanged,
    ProjectMissing,
    FolderChanged,
    /// The project's folder equals, contains or sits inside another
    /// project's folder, so its conversations cannot be told apart.
    RootShared,
    NotInProject,
    VerifyFailed,
    NotListed,
    ListFailed,
    Rejected,
    CreateFailed,
    LocalError,
    Stopping,
    /// Forwarding is paused from the phone until it is resumed on the Mac.
    Paused,
}

/// Why the result is not known. Something may have reached Codex, so it is
/// never retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Unknown {
    NoAck,
    /// thread/start may have created a conversation; the first message was
    /// not sent.
    CreateUnconfirmed,
    Disconnected,
    AnalysisTimeout,
    NoActivity,
    ReadErrors,
    Uncorrelated,
    Stopping,
}

/// Whose setting keeps an answer off the phone, so the message can say
/// where to change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum StatusOnly {
    /// The conversation's own grant (or a route set up that way).
    Chat,
    /// The shared project it was asked through.
    Project,
    /// The project allows answers, but the chat's own grant is narrower.
    ChatInProject,
}

/// How a finished answer may come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gateway) enum Reply {
    Text,
    StatusOnly(StatusOnly),
    /// Allowed, but the last check before showing it didn't pass.
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gateway) enum Outcome {
    /// Finished with an answer that may be shown.
    Answer(String),
    /// Finished; the user chose status only for it.
    Done(StatusOnly),
    /// Finished, but the account or conversation couldn't be checked again,
    /// so the answer is held back. Never described as the user's choice.
    Unverified,
    /// Finished while forwarding was paused: the answer is held back.
    Withheld,
    NoAnswer,
    Ambiguous,
    Stopped,
    Failed,
    Renamed,
    Unknown(Unknown),
    NotSent(NotSent),
}

impl Outcome {
    /// The same result with any answer text held back.
    pub fn without_body(&self) -> Outcome {
        match self {
            Outcome::Answer(_) => Outcome::Withheld,
            other => other.clone(),
        }
    }

    /// Whether the request may have reached Codex.
    pub fn reached_codex(&self) -> bool {
        !matches!(self, Outcome::NotSent(_))
    }

    /// The short state word, as in "已完成" or "结果未知".
    pub fn state(&self, lang: PhoneLanguage) -> &'static str {
        match self {
            Outcome::Answer(_)
            | Outcome::Done(_)
            | Outcome::Unverified
            | Outcome::Withheld
            | Outcome::NoAnswer
            | Outcome::Ambiguous => lang.pick("已完成", "done"),
            Outcome::Stopped => lang.pick("已停止", "stopped"),
            Outcome::Failed => lang.pick("失败", "failed"),
            Outcome::Renamed => lang.pick("已改名", "renamed"),
            Outcome::Unknown(_) => lang.pick("结果未知", "result unknown"),
            Outcome::NotSent(NotSent::Busy) => lang.pick("处理中", "busy"),
            Outcome::NotSent(_) => lang.pick("没有发送", "not sent"),
        }
    }

    /// The full message for `source`, e.g. "商城 · 支付异常".
    pub fn message(&self, lang: PhoneLanguage, source: &str) -> Message {
        let msg = Message::status(lang, source, self.state(lang));
        match self {
            Outcome::Answer(text) => msg.section(answer_body(lang, text, Source::Codex)),
            Outcome::Done(why) => msg.line(why.line(lang)),
            Outcome::Unverified => msg.line(lang.pick(
                "无法再次核对 Codex 账号或会话，回答没有发回。请到 Codex 查看。",
                "The Codex account or conversation couldn't be checked again, so the answer was held back. Read it in Codex.",
            )),
            Outcome::Withheld => msg.line(lang.pick(
                "转发已暂停，回答没有发回。请到 Codex 查看。",
                "Forwarding is paused, so the answer was not sent. Check Codex.",
            )),
            Outcome::NoAnswer => {
                msg.line(lang.pick("没有返回最终回答。", "No final answer was reported."))
            }
            Outcome::Ambiguous => msg.line(lang.pick(
                "最终回答不止一个，请到 Codex 查看。",
                "There was more than one final answer; check Codex.",
            )),
            Outcome::Stopped | Outcome::Renamed => msg,
            Outcome::Failed => {
                msg.line(lang.pick("请到 Codex 查看原因。", "Check Codex for the reason."))
            }
            Outcome::Unknown(why) => msg.line(why.line(lang)).section(lang.pick(
                "请先到 Codex 查看，避免重复提交。",
                "Check Codex before sending it again.",
            )),
            Outcome::NotSent(NotSent::Busy) => msg.line(lang.pick(
                "这条没有发送。等上一条完成后再发。",
                "This message was not sent. Send it again after the previous one finishes.",
            )),
            Outcome::NotSent(why) => msg.line(why.line(lang)),
        }
    }
}

impl StatusOnly {
    /// Why the answer stayed on the Mac, and which setting to change.
    pub fn line(self, lang: PhoneLanguage) -> &'static str {
        match self {
            StatusOnly::Chat => lang.pick(
                "仅发送状态。要看回答，在 Mac 的「会话」中点「仅状态」，改为「状态和回答」。",
                "Status only. To get answers, click Status only under Conversations on the Mac and choose Status + answer.",
            ),
            StatusOnly::Project => lang.pick(
                "该项目设了「仅状态」。在 Mac 的「会话」中修改该项目即可。",
                "This project is set to Status only. Change the project under Conversations on the Mac.",
            ),
            StatusOnly::ChatInProject => lang.pick(
                "该会话单独设了「仅状态」。在 Mac 的「会话」中修改该会话即可。",
                "This chat has its own Status only setting. Change this chat under Conversations on the Mac.",
            ),
        }
    }
}

impl NotSent {
    pub fn line(self, lang: PhoneLanguage) -> &'static str {
        match self {
            NotSent::Busy => {
                lang.pick("上一条还在处理。", "The previous request is still running.")
            }
            NotSent::QueueFull => lang.pick("这个会话的待办已满。请等一项完成后再发。","This chat's queue is full. Wait for a task to finish and resend."),
            NotSent::FileRead => lang.pick("微信没有交付可读取的文件，请重发。","No readable file arrived from WeChat. Please resend it."),
            NotSent::FileTooLarge => lang.pick("文件超过 16 MiB，请压缩或分开发送。","The file exceeds 16 MiB. Compress or split it and resend."),
            NotSent::FileStage => lang.pick("Mac 无法暂存附件，请检查存储空间或稍后重试。","The Mac could not stage the file. Check available space or retry shortly."),
            NotSent::TooMany => lang.pick(
                "同时处理的请求太多，请稍后再发。",
                "Too many requests are running; try again shortly.",
            ),
            NotSent::CodexUnavailable => {
                lang.pick("Codex 现在不可用。", "Codex is unavailable right now.")
            }
            NotSent::Revoked => lang.pick(
                "授权已失效，请在 Mac 上重新授权。",
                "Access was removed; grant it again on the Mac.",
            ),
            NotSent::AccountChanged => lang.pick(
                "Codex 账号或工作区变了，项目授权已暂停。",
                "The Codex account or workspace changed; the project grant is paused.",
            ),
            NotSent::ProjectMissing => lang.pick(
                "项目已不存在或读不到。",
                "The project is missing or unreadable.",
            ),
            NotSent::FolderChanged => lang.pick(
                "项目文件夹变了，请在 Mac 上重新授权。",
                "The project folder changed; grant it again on the Mac.",
            ),
            NotSent::RootShared => lang.pick(
                "项目文件夹与其他项目重叠，暂不能使用。请在 Codex 中调整后再试。",
                "The project folder overlaps another project, so it cannot be used. Fix it in Codex, then try again.",
            ),
            NotSent::NotInProject => lang.pick(
                "会话已不在这个项目里，或已归档。",
                "The conversation left this project or was archived.",
            ),
            NotSent::VerifyFailed => lang.pick(
                "会话核对没有通过。",
                "The conversation could not be verified.",
            ),
            NotSent::NotListed => lang.pick(
                "会话不在这台 Mac 的会话列表里。",
                "The conversation is not in this Mac's conversation list.",
            ),
            NotSent::ListFailed => lang.pick(
                "读不到会话列表。",
                "The conversation list could not be read.",
            ),
            NotSent::Rejected => lang.pick("Codex 拒绝了这次请求。", "Codex rejected the request."),
            NotSent::CreateFailed => lang.pick(
                "新会话没有建成。",
                "The new conversation could not be created.",
            ),
            NotSent::LocalError => {
                lang.pick("这台 Mac 上出错了。", "Something failed on this Mac.")
            }
            NotSent::Stopping => lang.pick("wx2gpt 正在停止。", "wx2gpt is stopping."),
            NotSent::Paused => lang.pick(
                "转发已暂停，请在 Mac 上恢复。",
                "Forwarding is paused; resume it on the Mac.",
            ),
        }
    }
}

impl Unknown {
    fn line(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Unknown::NoAck => lang.pick(
                "没有收到 Codex 的确认，不会重试。",
                "Codex did not confirm it; not retried.",
            ),
            Unknown::CreateUnconfirmed => lang.pick(
                "Codex 没有确认新会话是否已建好，第一条消息没有发送，也不会重试。",
                "Codex did not confirm whether the new conversation was created. Your first message was not sent and is not retried.",
            ),
            Unknown::AnalysisTimeout => lang.pick(
                "分析超过 3 分钟，已停止等待。请重新发起分析。",
                "No analysis after 3 minutes. Request a new analysis to try again.",
            ),
            Unknown::Disconnected => {
                lang.pick("和 Codex 的连接断了。", "The connection to Codex closed.")
            }
            Unknown::NoActivity => lang.pick(
                "30 分钟看不到进展，已停止跟踪。",
                "No progress for 30 minutes; stopped following it.",
            ),
            Unknown::ReadErrors => lang.pick(
                "多次读不到会话状态，已停止跟踪。",
                "The conversation could not be read repeatedly; stopped following it.",
            ),
            Unknown::Uncorrelated => lang.pick(
                "无法确认是哪一次的结果。",
                "The result could not be matched to this request.",
            ),
            Unknown::Stopping => lang.pick(
                "wx2gpt 正在停止，已停止跟踪。",
                "wx2gpt is stopping; stopped following it.",
            ),
        }
    }
}
