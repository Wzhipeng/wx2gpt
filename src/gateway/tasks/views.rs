//! Phone text for tasks. Only labels, states and times: never bodies.

use crate::gateway::copy::{numbered_list, Message, PhoneLanguage};
use crate::platform::local_time::clock_at;

use super::{State, Summary, Task, Via};

/// Tasks shown in one list.
pub(in crate::gateway) const LIST_LIMIT: usize = 9;

impl State {
    pub fn word(self, lang: PhoneLanguage) -> &'static str {
        match self {
            State::Waiting => lang.pick("本机排队", "waiting on Mac"),
            State::Submitted => lang.pick("准备中", "preparing"),
            State::Queued => lang.pick("Codex 已排队", "queued in Codex"),
            State::Running => lang.pick("处理中", "running"),
            State::Succeeded => lang.pick("已完成", "done"),
            State::Failed => lang.pick("失败", "failed"),
            State::Stopped => lang.pick("已停止", "stopped"),
            State::Refused => lang.pick("没有发送", "not sent"),
            State::Unknown => lang.pick("结果未知", "result unknown"),
        }
    }
}

impl Via {
    fn word(self, lang: PhoneLanguage) -> &'static str {
        match self {
            Via::Selected => lang.pick("当前会话", "current conversation"),
            Via::Once => lang.pick("只问一次", "one message"),
            Via::Command => lang.pick("指令", "command"),
            Via::Shortcut => lang.pick("快捷任务", "shortcut"),
            Via::Scheduled => lang.pick("定时任务", "scheduled"),
            Via::New => lang.pick("新会话", "new conversation"),
            Via::Voice => lang.pick("语音", "voice"),
            Via::File => lang.pick("文件", "file"),
        }
    }
}

pub(in crate::gateway) fn receipt(lang: PhoneLanguage, label: &str, via: Via, id: u64) -> String {
    let source = match via {
        Via::File => lang.pick("文件", "file"),
        Via::Voice => lang.pick("语音", "voice"),
        _ => lang.pick("任务", "task"),
    };
    format!("{label} · {source} #{id}")
}

fn line(lang: PhoneLanguage, task: &Task) -> String {
    let mut line = format!(
        "{}{}{}",
        receipt(lang, &task.label, task.via, task.id),
        lang.state_gap(),
        task.state.word(lang)
    );
    if task.delivery == Some(false) {
        line.push_str(lang.pick(" · 微信送达未确认", " · delivery unconfirmed"));
    }
    line
}

/// "任务" with numbered lines, newest first.
pub(in crate::gateway) fn list(lang: PhoneLanguage, numbered: &[(usize, &Task)]) -> String {
    let head = Message::head(lang.pick("任务", "Tasks"));
    if numbered.is_empty() {
        return head
            .line(lang.pick("还没有任务记录。", "No recent tasks."))
            .render();
    }
    let lines: Vec<(usize, String)> = numbered.iter().map(|(n, t)| (*n, line(lang, t))).collect();
    head.section(numbered_list(
        lang,
        lines.iter().map(|(n, s)| (*n, s.as_str())),
    ))
    .next(lang.pick(
        "回复左侧序号看详情。发「取回 序号」查原回答。",
        "Reply with the list number for details, or send result NUMBER to find the answer.",
    ))
    .render()
}

/// One task: state, times and how it was sent. A running managed turn
/// also shows its controls, only here.
pub(in crate::gateway) fn detail(lang: PhoneLanguage, task: &Task) -> String {
    let times = if task.updated > task.submitted {
        format!(
            "{} {} · {} {}",
            lang.pick("提交", "sent"),
            clock_at(task.submitted),
            lang.pick("更新", "updated"),
            clock_at(task.updated)
        )
    } else {
        format!("{} {}", lang.pick("提交", "sent"), clock_at(task.submitted))
    };
    let msg = Message::head(line(lang, task)).line(times).line(format!(
        "{} {}",
        lang.pick("来自", "via"),
        task.via.word(lang)
    ));
    match &task.control {
        Some(c) => msg
            .section(match lang {
                PhoneLanguage::Chinese => format!(
                    "要调整：/steer {} {} 内容\n要停止：/stop {} {}",
                    c.alias, c.code, c.alias, c.code
                ),
                PhoneLanguage::English => format!(
                    "To steer: /steer {} {} TEXT\nTo stop: /stop {} {}",
                    c.alias, c.code, c.alias, c.code
                ),
            })
            .render(),
        None => msg.render(),
    }
}

/// "今日": finished counts for the local day, or since the start if that
/// was today.
pub(in crate::gateway) fn summary(lang: PhoneLanguage, s: &Summary) -> String {
    let head = match s.started_today.map(clock_at) {
        Some(at) => match lang {
            PhoneLanguage::Chinese => format!("今日（{at} 启动后）"),
            PhoneLanguage::English => format!("Today (since wx2gpt started at {at})"),
        },
        None => lang.pick("今日", "Today").to_owned(),
    };
    let c = s.counts;
    let mut parts = vec![format!("{} {}", lang.pick("完成", "done"), c.succeeded)];
    for (n, word) in [
        (c.failed, lang.pick("失败", "failed")),
        (c.stopped, lang.pick("已停止", "stopped")),
        (c.unknown, lang.pick("未知", "unknown")),
        (c.refused, lang.pick("没有发送", "not sent")),
    ] {
        if n > 0 {
            parts.push(format!("{word} {n}"));
        }
    }
    let mut msg = Message::head(head).line(parts.join(" · "));
    if s.active > 0 {
        msg = msg.line(format!("{} {}", lang.pick("处理中", "running"), s.active));
    }
    msg.next(match lang {
        PhoneLanguage::Chinese => format!("发{}看列表。", lang.quote("任务")),
        PhoneLanguage::English => format!("Send {} for the list.", lang.quote("tasks")),
    })
    .render()
}
