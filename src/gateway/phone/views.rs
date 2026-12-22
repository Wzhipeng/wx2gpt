//! Phone text for navigation: menus, project pages, status, help and the
//! reasons plain text was held back. Everything goes through the shared
//! [`Message`] shape.

use crate::gateway::copy::{numbered_list, Message, PhoneLanguage};
use crate::gateway::Gateway;
use crate::platform::local_time::clock_at;
use crate::platform::lock;

use super::{Idle, Item, Listing, Older, Purpose, Resume, Snapshot, Stamp, Waits, Where, Why};

impl Gateway {
    /// How an item reads in a menu.
    pub(in crate::gateway) fn item_label(&self, item: &Item) -> String {
        match item {
            Item::Target(t) => self.target_label(t),
            Item::Project(alias) => format!(
                "{} · {}",
                self.t("项目", "Project"),
                self.project_label(alias)
            ),
            Item::DotPrompt => "Dot".to_owned(),
            Item::Task(id) => lock(&self.tasks)
                .get(*id)
                .map_or_else(String::new, |t| t.label.clone()),
            Item::Topic(topic) => format!("{}  {}", clock_at(topic.at), topic.title),
        }
    }

    fn numbered(&self, items: &[(usize, Item)]) -> String {
        let lines: Vec<(usize, String)> = items
            .iter()
            .map(|(n, i)| (*n, self.item_label(i)))
            .collect();
        numbered_list(self.lang, lines.iter().map(|(n, s)| (*n, s.as_str())))
    }

    /// "回复编号选择，或发「取消」。"
    fn choose_or_cancel(&self) -> String {
        match self.lang {
            PhoneLanguage::Chinese => format!("回复编号选择，或发{}。", self.q("取消")),
            PhoneLanguage::English => format!("Reply with a number, or send {}.", self.q("cancel")),
        }
    }

    /// A menu of destinations for switching, one message, or a held message.
    pub(in crate::gateway) fn menu_text(
        &self,
        purpose: &Purpose,
        items: &[(usize, Item)],
    ) -> String {
        self.menu_with(purpose, items, None)
    }

    /// A menu, with an optional extra line under its explanation.
    fn menu_with(&self, purpose: &Purpose, items: &[(usize, Item)], note: Option<&str>) -> String {
        let (head, line) = match purpose {
            Purpose::Once => (
                self.t("只问一次", "Ask once"),
                self.t("只把下一条发过去，之后回到原来的会话。", "Only your next message goes there; then you are back."),
            ),
            Purpose::Hold => (
                self.t("这条没有发送", "Not sent"),
                self.t(
                    "刚收到另一个会话的结果，不确定这条要发给谁。选好后请重发，只发这一条。",
                    "A result from another conversation just arrived, so it is unclear where this goes. Choose, then send it again; only that message goes there.",
                ),
            ),
            _ => (
                self.t("切换会话", "Switch conversation"),
                self.t("选好之前，消息不会转发。", "Nothing is forwarded until you choose."),
            ),
        };
        let msg = Message::head(head).line(line);
        let msg = match note {
            Some(note) => msg.line(note),
            None => msg,
        };
        msg.section(self.numbered(items))
            .next(self.choose_or_cancel())
            .render()
    }

    /// Search results to switch to. `partial` says more may exist.
    pub(in crate::gateway) fn found_text(&self, items: &[(usize, Item)], partial: bool) -> String {
        let note = partial.then(|| {
            self.t(
                "结果可能不全：匹配太多，或这次没能查完。发更完整的名称可以找得更准。",
                "This may be incomplete: too many matches, or the search could not finish. Send a fuller name to narrow it.",
            )
        });
        self.menu_with(&Purpose::Switch, items, note)
    }

    /// One page of a project's conversations.
    pub(in crate::gateway) fn project_page_text(
        &self,
        purpose: &Purpose,
        snapshot: &Snapshot,
        items: &[(usize, Item)],
    ) -> String {
        let project = snapshot.project().unwrap_or_default();
        let head = format!(
            "{}{}",
            self.project_label(project),
            if snapshot.pages() > 1 {
                format!("（{}/{}）", snapshot.page + 1, snapshot.pages())
            } else {
                String::new()
            }
        );
        let mut words: Vec<&str> = Vec::new();
        if snapshot.has_next() || snapshot.next_window().is_some() {
            words.push(self.t("下一页", "next"));
        }
        if snapshot.page > 0 {
            words.push(self.t("上一页", "prev page"));
        }
        if *purpose == Purpose::Switch {
            words.push(self.t("新建", "new"));
        }
        words.push(self.t("返回", "back"));
        let quoted: Vec<String> = words.iter().map(|w| self.q(w)).collect();
        let next = match self.lang {
            PhoneLanguage::Chinese => format!("回复编号选择，或发{}。", quoted.join("")),
            PhoneLanguage::English => {
                format!("Reply with a number, or send {}.", quoted.join(", "))
            }
        };
        let msg = Message::head(head);
        let msg = match &snapshot.listing {
            Listing::Project {
                threads, before, ..
            } if *before > 0 => msg.line(match self.lang {
                PhoneLanguage::Chinese => {
                    format!("第 {}–{} 个会话", before + 1, before + threads.len())
                }
                PhoneLanguage::English => {
                    format!("Conversations {}–{}", before + 1, before + threads.len())
                }
            }),
            _ => msg,
        };
        let msg = if items.is_empty() {
            msg.line(self.t("还没有会话。", "No conversations yet."))
        } else {
            let lines: Vec<(usize, String)> = items
                .iter()
                .map(|(n, item)| match item {
                    Item::Target(super::Target::Thread(t)) => (*n, t.title.clone()),
                    other => (*n, self.item_label(other)),
                })
                .collect();
            msg.section(numbered_list(
                self.lang,
                lines.iter().map(|(n, s)| (*n, s.as_str())),
            ))
        };
        // Past the last window, older conversations are found by name.
        let older = match &snapshot.listing {
            Listing::Project { older, .. } if !snapshot.has_next() => Some(older),
            _ => None,
        };
        let msg = match older {
            Some(Older::Load(_)) => msg.section(self.t(
                "还有更早的会话，发「下一页」继续加载。",
                "Older conversations follow; send \"next\" to load them.",
            )),
            Some(Older::Capped) => msg.section(match self.lang {
                PhoneLanguage::Chinese => format!(
                    "最多列出 {} 个会话。更早的可发{}查找。",
                    super::MAX_LISTED,
                    self.q("切到 名称")
                ),
                PhoneLanguage::English => format!(
                    "Up to {} conversations are listed. Send {} for older ones.",
                    super::MAX_LISTED,
                    self.q("switch to NAME")
                ),
            }),
            _ => msg,
        };
        msg.next(next).render()
    }

    /// Today's Dot messages, one page.
    pub(in crate::gateway) fn inbox_text(
        &self,
        snapshot: &Snapshot,
        items: &[(usize, Item)],
        since: Option<u64>,
    ) -> String {
        let head = match since {
            Some(s) => match self.lang {
                PhoneLanguage::Chinese => format!("Dot · 今日消息（{} 起）", clock_at(s)),
                PhoneLanguage::English => format!("Dot · today (since {})", clock_at(s)),
            },
            None => self.t("Dot · 今日消息", "Dot · today").to_owned(),
        };
        let next = if snapshot.has_next() {
            match self.lang {
                PhoneLanguage::Chinese => format!("回复编号预览，或发{}。", self.q("下一页")),
                PhoneLanguage::English => format!(
                    "Reply with a number to preview, or send {}.",
                    self.q("next")
                ),
            }
        } else {
            self.t("回复编号预览。", "Reply with a number to preview.")
                .to_owned()
        };
        Message::head(head)
            .line(self.t(
                "只含这台 Mac 今天转发过的 Dot 回复。",
                "Only Dot replies this Mac forwarded today.",
            ))
            .section(self.numbered(items))
            .next(next)
            .render()
    }

    /// Why plain text is held back, in one line.
    pub(in crate::gateway) fn paused_line(&self, why: Why) -> &'static str {
        match why {
            Why::Switching => self.t(
                "正在切换，转发已暂停。",
                "Forwarding is paused while you switch.",
            ),
            Why::Ended => self.t(
                "上一个会话空闲太久，已结束。",
                "The previous conversation ended after being idle.",
            ),
            Why::Unconfirmed => self.t(
                "切换没有确认送达，转发已暂停。",
                "The switch was not confirmed, so forwarding is paused.",
            ),
            Why::Revoked => self.t(
                "授权已失效，转发已暂停。",
                "Access was removed, so forwarding is paused.",
            ),
            Why::Dropped => self.t(
                "前面有消息没有处理，转发已暂停。",
                "An earlier message was not handled, so forwarding is paused.",
            ),
        }
    }

    /// The text for a paused destination, with the way back.
    pub(in crate::gateway) fn paused_message(&self, why: Why, resume: Option<Resume>) -> Message {
        self.not_sent(self.paused_line(why))
            .next(self.paused_next(why, resume))
    }

    /// The way back from a pause: cancel to the suspended destination,
    /// previous after an idle end, or a new choice.
    pub(in crate::gateway) fn paused_next(&self, why: Why, resume: Option<Resume>) -> String {
        let back = match resume {
            Some(Resume::Selection(s)) => Some(self.target_label(&s.target)),
            Some(Resume::Default) => self.default_label(),
            _ => None,
        };
        match (back, why) {
            (Some(label), _) => match self.lang {
                PhoneLanguage::Chinese => format!(
                    "发{}回到{}，或发{}重选。",
                    self.q("取消"),
                    self.q(&label),
                    self.q("切换")
                ),
                PhoneLanguage::English => format!(
                    "Send {} to go back to {}, or {} to choose again.",
                    self.q("cancel"),
                    self.q(&label),
                    self.q("switch")
                ),
            },
            (None, Why::Ended) => match self.lang {
                PhoneLanguage::Chinese => {
                    format!("发{}继续，或发{}重选。", self.q("上一个"), self.q("切换"))
                }
                PhoneLanguage::English => format!(
                    "Send {} to continue, or {} to choose.",
                    self.q("previous"),
                    self.q("switch")
                ),
            },
            (None, _) => self.switch_or_exit(),
        }
    }

    /// "发「切换」重选，或发「退出」回到安全聊天。"
    pub(in crate::gateway) fn switch_or_exit(&self) -> String {
        match (self.lang, self.default_label()) {
            (PhoneLanguage::Chinese, Some(d)) => {
                format!(
                    "发{}重选，或发{}回到{}。",
                    self.q("切换"),
                    self.q("退出"),
                    self.q(&d)
                )
            }
            (PhoneLanguage::Chinese, None) => format!("发{}重选。", self.q("切换")),
            (PhoneLanguage::English, Some(d)) => format!(
                "Send {} to choose, or {} to go back to {}.",
                self.q("switch"),
                self.q("exit"),
                self.q(&d)
            ),
            (PhoneLanguage::English, None) => format!("Send {} to choose.", self.q("switch")),
        }
    }

    /// Where plain text goes, idle time and what is pending. Reading it
    /// changes nothing.
    pub(in crate::gateway) fn status_text(&self) -> String {
        let now = Stamp::now();
        let (place, idle, waits, loading) = {
            let mut phone = lock(&self.phone);
            (
                phone.place(now),
                phone.idle(now),
                phone.waits(),
                phone.loading,
            )
        };
        let current = match &place {
            Where::Target(t) => self.target_label(t),
            Where::Default => self
                .default_label()
                .unwrap_or_else(|| self.t("没有选中", "nothing selected").to_owned()),
            Where::Paused(_) => self.t("暂停转发", "paused").to_owned(),
        };
        let mut msg = Message::head(self.t("状态", "Status")).line(format!(
            "{}{}{current}",
            self.t("当前", "Now"),
            self.lang.state_gap()
        ));
        msg = match idle {
            Some(Idle::Working) => msg.line(self.t(
                "有任务在处理，不计空闲时间。",
                "A task is running; idle time does not count.",
            )),
            Some(Idle::Minutes(left, _)) => msg.line(match self.lang {
                PhoneLanguage::Chinese => format!("空闲 {left} 分钟后结束。"),
                PhoneLanguage::English => format!("Ends after {left} more idle min."),
            }),
            None => msg,
        };
        if let Where::Paused(why) = place {
            msg = msg.line(self.paused_line(why));
        }
        if loading {
            msg = msg.line(self.t("正在加载列表。", "Loading a list."));
        }
        match waits {
            Some(Waits::Choice) => {
                msg = msg.line(self.t("在等你回复编号。", "Waiting for a number."))
            }
            Some(Waits::Text) => msg = msg.line(self.t("在等你输入。", "Waiting for your text.")),
            Some(Waits::List) | None => {}
        }
        if self.dispatch_paused() {
            msg = msg.line(self.t(
                "全部转发已暂停，请在 Mac 上恢复。",
                "All forwarding is paused; resume it on the Mac.",
            ));
        }
        let active = lock(&self.tasks)
            .list()
            .filter(|t| !t.state.finished())
            .count();
        if active > 0 {
            msg = msg.line(match self.lang {
                PhoneLanguage::Chinese => format!("处理中{}{active} 个任务", self.lang.state_gap()),
                PhoneLanguage::English => format!("Running: {active} tasks"),
            });
        }
        msg.render()
    }

    /// Chinese-first help: every example works by itself, slash commands
    /// stay under /help.
    /// Everyday flow first, then checking work, then the way out. Slash
    /// commands stay behind /help.
    pub(in crate::gateway) fn help_text(&self) -> String {
        let gap = self.lang.state_gap();
        let row = |word: &str, what: &str| format!("{word}{gap}{what}");
        let everyday = [
            row(
                self.t("切换", "switch"),
                self.t("选会话，回复编号", "pick a conversation by number"),
            ),
            row(
                self.t("切到 商城", "switch to shop"),
                self.t("按名字找", "find by name"),
            ),
            row(
                self.t("只问", "once"),
                self.t(
                    "下一条发到别处，之后回来",
                    "next message elsewhere, then back",
                ),
            ),
            row(
                self.t("上一个", "previous"),
                self.t("回到上一个会话", "back to the previous conversation"),
            ),
            row(
                self.t("原文：切换", "literal: switch"),
                self.t("把这个词当普通文字发", "send the word as text"),
            ),
        ];
        let mut checking = vec![
            row(
                self.t("状态", "status"),
                self.t("消息现在发往哪里", "where messages go now"),
            ),
            row(
                self.t("任务", "tasks"),
                self.t("任务和详情", "tasks and details"),
            ),
            row(
                self.t("快捷", "shortcuts"),
                self.t("快捷任务和定时任务", "shortcuts and schedules"),
            ),
            row(
                self.t("今日", "today"),
                self.t("今天的汇总", "today's summary"),
            ),
            row(
                self.t("检查", "check"),
                self.t("这台 Mac 的连接", "this Mac's connections"),
            ),
        ];
        if self.dot.is_some() || self.events.is_some() {
            checking.push(row(
                self.t("Dot", "dot"),
                self.t("发一条给 Dot", "one message to Dot"),
            ));
        }
        if self.topics.is_some() {
            checking.push(row(
                self.t("今日消息", "dot inbox"),
                self.t("今天的 Dot 消息", "today's Dot messages"),
            ));
        }
        let exit = match self.default_label() {
            Some(d) => format!("{}{}", self.t("回到", "back to "), d),
            None => self.t("清除选择", "clear the selection").to_owned(),
        };
        let way_out = [
            row(
                self.t("取消", "cancel"),
                self.t("放弃这次切换", "abandon this switch"),
            ),
            row(self.t("退出", "exit"), &exit),
            row(
                self.t("暂停", "pause"),
                self.t(
                    "停止全部转发，到 Mac 上恢复",
                    "stop all forwarding; resume on the Mac",
                ),
            ),
        ];
        Message::head(self.t("帮助", "Help"))
            .section(everyday.join("\n"))
            .section(checking.join("\n"))
            .section(way_out.join("\n"))
            .next(self.t(
                "取消和退出不会停止进行中的任务。发送图片或文件后按提示操作。",
                "Cancel and exit do not stop running tasks. Send a photo or file for options.",
            ))
            .render()
    }
}
