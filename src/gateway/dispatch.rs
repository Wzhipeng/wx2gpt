//! One inbound message at a time: slash commands, phone words, pending
//! inputs and where ordinary text goes.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;

use crate::platform::{self, lock};
use crate::wechat;

use super::commands::{self, Command};
use super::config::{self, RouteMode};
use super::copy::{Message, PhoneLanguage};
use super::intake::{Arrival, Envelope};
use super::phone::{self, Ended, Input, Item, Plain, Purpose, Stamp, Target, Why};
use super::tasks::Via;
use super::Gateway;

impl Gateway {
    pub(super) fn dispatch(self: &Arc<Self>, envelope: Envelope) {
        println!("INBOUND");
        if !self.access_current() {
            return;
        }
        self.follow_saved_pause();
        self.forget_ended_grants();
        let Envelope { message, arrival } = envelope;
        let now = Stamp::now();
        lock(&self.phone).observe_clock(now);
        let context = message.context;
        if !wechat::fresh(message.create_ms, platform::now_ms(), 0) || message.oversize {
            self.cancel_actions();
            // A slow send or sleep may have aged it, or it is too long. Its
            // meaning is unknown, so nothing that follows may act on a guess.
            {
                let mut phone = lock(&self.phone);
                phone.clear_pending();
                phone.pause(Why::Dropped, now);
            }
            let line = if message.oversize {
                match self.lang {
                    PhoneLanguage::Chinese => {
                        format!("消息太长，上限 {} 字节。", wechat::MAX_INBOUND_TEXT)
                    }
                    PhoneLanguage::English => {
                        format!("Too long; the limit is {} bytes.", wechat::MAX_INBOUND_TEXT)
                    }
                }
            } else {
                self.t(
                    "这条消息到得太晚，没有处理。",
                    "This message arrived too late to handle.",
                )
                .to_owned()
            };
            let resume = lock(&self.phone).resume(Stamp::now());
            return self.say(
                &context,
                &self
                    .not_sent(&line)
                    .next(self.paused_next(Why::Dropped, resume)),
            );
        }
        // Written before the default chat's level last changed: nothing in
        // it may act under the new level, whatever it says or names. The
        // same millisecond counts as before: order within it is unknown.
        if self.default_since_ms > 0 && message.create_ms <= self.default_since_ms {
            lock(&self.phone).pause(Why::Dropped, now);
            return self.say(
                &context,
                &self.not_sent(self.t(
                    "这条早于权限更改，请重新发送。",
                    "This was sent before the permission change; send it again.",
                )),
            );
        }
        if let Some(media) = message.incoming {
            return self.receive_media(media, &context, arrival);
        }
        if self.action_command(&message.text, &context, arrival) {
            return;
        }
        match commands::parse(&message.text) {
            Command::Plain => match phone::parse(&message.text) {
                // Ordinary text after all when no approval waits for it.
                Some(phone::Intent::Approval { approve, code }) => {
                    if !self.answer_approval(approve, code.as_deref(), &context, arrival) {
                        self.plain(message.text.trim().to_owned(), context, arrival);
                    }
                }
                Some(intent) => self.handle_intent(intent, context, arrival),
                None => self.plain(message.text.trim().to_owned(), context, arrival),
            },
            Command::Say(text) => self.plain(text, context, arrival),
            Command::Menu => self.handle_intent(phone::Intent::Switch, context, arrival),
            Command::Leave => self.handle_intent(phone::Intent::Exit, context, arrival),
            Command::Use(alias) => self.use_alias(&alias, context),
            Command::Usage(usage) => self.refuse_command(&usage.line(self.lang), &context),
            Command::Unknown => {
                self.refuse_command(self.t("不认识这个指令。", "Unknown command."), &context)
            }
            Command::Help => {
                let mut text = commands::help(
                    self.t(commands::HELP_ZH, commands::HELP),
                    self.timing().idle_minutes,
                );
                if self.dot.is_some() || self.events.is_some() {
                    text.push('\n');
                    text.push_str(self.t(commands::DOT_HELP_ZH, commands::DOT_HELP));
                }
                let _ = self.reply(&context, &text);
            }
            Command::Routes => {
                let _ = self.reply(&context, &self.routes_text());
            }
            Command::Status(None) => {
                let _ = self.reply(&context, &self.status_text());
            }
            Command::Status(Some(alias)) => self.alias_status(&alias, &context),
            Command::Ask { alias, text } => self.ask_command(&alias, text, context),
            Command::Steer { alias, code, text } => {
                self.control(&alias, &code, Some(text), context)
            }
            Command::Stop { alias, code } => self.control(&alias, &code, None, context),
            Command::Dot(text) => self.dot_request(text, context),
        }
    }

    /// A failed command: nothing is sent, and no earlier destination stays
    /// armed through it.
    fn refuse_command(&self, line: &str, context: &str) {
        lock(&self.phone).pause(Why::Dropped, Stamp::now());
        self.say(context, &self.not_sent(line).next(self.help_next()));
    }

    fn help_next(&self) -> String {
        match self.lang {
            PhoneLanguage::Chinese => format!("发{}看用法。", self.q("帮助")),
            PhoneLanguage::English => format!("Send {} for usage.", self.q("help")),
        }
    }

    /// Ordinary text: a pending input first, then a held short follow-up,
    /// then the confirmed destination. Never a guess, never a fallback.
    pub(super) fn plain(self: &Arc<Self>, text: String, context: String, a: Arrival) {
        let now = Stamp::now();
        let revision = self.access.revision();
        let input = {
            let mut phone = lock(&self.phone);
            if phone.loading {
                None
            } else {
                Some(phone.input(a, now, revision))
            }
        };
        let refusal = match input {
            None => self.not_sent(self.t(
                "列表还在加载，请稍候再选。",
                "A list is still loading; choose shortly.",
            )),
            Some(Input::None) => return self.forward_plain(text, context, a),
            Some(Input::Form(form)) => return self.handle_form(form, text, context),
            Some(Input::Stale) => self
                .not_sent(self.t(
                    "上一个菜单或提示已过期，或没有确认送达。",
                    "The last menu or prompt expired or was not delivered.",
                ))
                .next(self.paused_next(Why::Switching, lock(&self.phone).resume(Stamp::now()))),
            Some(Input::Early) => self.not_sent(self.t(
                "这条早于菜单送达，请重新发送。",
                "This was sent before the menu arrived; send it again.",
            )),
            Some(Input::Choosing) => self
                .not_sent(self.t("正在选择会话。", "A choice is pending."))
                .next(match self.lang {
                    PhoneLanguage::Chinese => format!("回复编号选择，或发{}。", self.q("取消")),
                    PhoneLanguage::English => {
                        format!("Reply with a number, or send {}.", self.q("cancel"))
                    }
                }),
            Some(Input::Preview) => self.preview_hint(),
        };
        self.say(&context, &refusal);
    }

    fn forward_plain(self: &Arc<Self>, text: String, context: String, a: Arrival) {
        let now = Stamp::now();
        let (held, plain) = {
            let mut phone = lock(&self.phone);
            let held = phone.take_hold(&text, a, now);
            let plain = if held.is_some() {
                None
            } else {
                Some(phone.plain(a, now))
            };
            (held, plain)
        };
        if let Some(late) = held {
            return self.offer_hold(late, &context);
        }
        match plain {
            Some(Plain::Target(target)) => self.deliver_to(target, text, context, Via::Selected),
            Some(Plain::Default) => match &self.default_alias {
                Some(d) => self.deliver_to(Target::Route(d.clone()), text, context, Via::Selected),
                None => self.say(
                    &context,
                    &self
                        .not_sent(self.t("没有选中会话。", "No conversation is selected."))
                        .next(match self.lang {
                            PhoneLanguage::Chinese => {
                                format!("发{}选择，或用 /ask 别名 内容。", self.q("切换"))
                            }
                            PhoneLanguage::English => format!(
                                "Send {} to choose, or use /ask ALIAS TEXT.",
                                self.q("switch")
                            ),
                        }),
                ),
            },
            Some(Plain::Early) => self.say(
                &context,
                &self.not_sent(self.t(
                    "这条早于切换生效，请重新发送。",
                    "This was sent before the switch took effect; send it again.",
                )),
            ),
            Some(Plain::Paused(why)) => {
                let resume = lock(&self.phone).resume(Stamp::now());
                self.say(&context, &self.paused_message(why, resume));
            }
            Some(Plain::Ended(ended)) => self.expired_selection(ended, context),
            None => {}
        }
    }

    /// A short message right after a late result from another conversation:
    /// the user picks where it goes; it is never delivered on a guess.
    fn offer_hold(&self, late: Target, context: &str) {
        let current = lock(&self.phone)
            .selection(Stamp::now())
            .or_else(|| self.default_alias.clone().map(Target::Route));
        let mut entries = vec![Item::Target(late)];
        if let Some(current) = current {
            if !entries.contains(&Item::Target(current.clone())) {
                entries.push(Item::Target(current));
            }
        }
        self.offer_menu(Purpose::Hold, entries, None, context, |items| {
            self.menu_text(&Purpose::Hold, items)
        });
    }

    /// The selection ended after its idle time. The text is never sent. If
    /// the conversation was provably still busy at the idle deadline (a turn
    /// that started no later than the deadline and was running then), the
    /// selection is offered back after fresh permission checks, once the
    /// notice is confirmed delivered and nothing changed meanwhile. The user
    /// sends again explicitly.
    fn expired_selection(self: &Arc<Self>, ended: Ended, context: String) {
        let label = self.target_label(&ended.target);
        let minutes = ended.ttl.as_secs() / 60;
        let refused = self
            .not_sent(&match self.lang {
                PhoneLanguage::Chinese => {
                    format!("{}空闲 {minutes} 分钟，已结束。", self.q(&label))
                }
                PhoneLanguage::English => {
                    format!("{} ended after {minutes} idle min.", self.q(&label))
                }
            })
            .next(self.paused_next(Why::Ended, None));
        let slot = match &ended.target {
            Target::Route(alias) => match self.slot(alias) {
                Some(s) if s.config.thread_id.is_some() => Some(s),
                _ => return self.say(&context, &refused),
            },
            Target::Thread(_) => None,
            Target::Topic(_) => return self.say(&context, &refused),
        };
        let Some(deadline) = ended.deadline else {
            return self.say(&context, &refused);
        };
        if !self.still_granted(&ended.target) || self.loading.swap(true, Ordering::SeqCst) {
            return self.say(&context, &refused);
        }
        let epoch = lock(&self.phone).begin_load(Stamp::now());
        let gateway = self.clone();
        thread::spawn(move || {
            let _loading = phone::LoadingGuard(&gateway);
            let turns = match (&ended.target, &slot) {
                (Target::Thread(t), _) => gateway.verified_thread_turns(t),
                (Target::Route(_), Some(slot)) => gateway.verified_route_turns(slot),
                _ => None,
            };
            let now = Stamp::now();
            let resume = turns
                .as_ref()
                .and_then(crate::codex::turn_times)
                .zip(now.unix_secs())
                .and_then(|(times, unix_now)| {
                    super::timing::covered_deadline(&times, deadline, ended.ttl.as_secs(), unix_now)
                        .map(|since| now.ago(unix_now.saturating_sub(since)))
                });
            if !lock(&gateway.phone).end_load(epoch) {
                return gateway.say(&context, &refused);
            }
            let Some(since) = resume else {
                return gateway.say(&context, &refused);
            };
            let notice = gateway
                .not_sent(gateway.t(
                    "空闲时限到时 Codex 仍在运行，已保留这个会话。",
                    "Codex was still running at the idle limit, so this conversation stays selected.",
                ))
                .next(gateway.t("请重新发送。", "Please send it again."));
            if let Some(boundary) = gateway.send_marked(&context, &notice) {
                let mut phone = lock(&gateway.phone);
                if phone.epoch == epoch {
                    phone.activate(ended.target, ended.key, boundary, since, ended.ttl);
                }
            }
        });
    }

    /// `/ask ALIAS TEXT`: one message to a configured route.
    fn ask_command(self: &Arc<Self>, alias: &str, text: String, context: String) {
        if self.typed_slot(alias).is_some() {
            return self.deliver_to(Target::Route(alias.to_owned()), text, context, Via::Command);
        }
        let msg = match self.project(alias) {
            Some(_) => self
                .not_sent(self.t(
                    "项目要先选一个会话。",
                    "Choose a conversation in the project first.",
                ))
                .next(match self.lang {
                    PhoneLanguage::Chinese => format!("发{}。", self.q(&format!("切到 {alias}"))),
                    PhoneLanguage::English => {
                        format!("Send {}.", self.q(&format!("switch to {alias}")))
                    }
                }),
            None => self.unknown_alias(),
        };
        self.say(&context, &msg);
    }

    pub(super) fn unknown_alias(&self) -> Message {
        self.not_sent(self.t("没有这个别名。", "No such alias."))
            .next(match self.lang {
                PhoneLanguage::Chinese => format!("发 /routes 查看，或发{}。", self.q("切换")),
                PhoneLanguage::English => {
                    format!("Send /routes to list them, or {}.", self.q("switch"))
                }
            })
    }

    fn alias_status(&self, alias: &str, context: &str) {
        let msg = match (self.typed_slot(alias), self.project(alias)) {
            (Some(slot), _) => {
                let label = self.route_label(alias);
                let runtime = lock(&slot.runtime);
                let state = match (slot.config.mode, runtime.busy) {
                    (_, true) => self.t("处理中", "busy"),
                    (RouteMode::Managed, false) => self.t("空闲", "idle"),
                    // The bridge cannot see what the desktop conversation is doing.
                    (RouteMode::Existing, false) => {
                        self.t("没有本桥的请求", "no request from here")
                    }
                };
                Message::status(self.lang, &label, state)
            }
            (None, Some(p)) => Message::head(format!(
                "{} · {}",
                self.t("项目", "Project"),
                self.project_label(&p.alias)
            ))
            .next(match self.lang {
                PhoneLanguage::Chinese => format!("发{}选会话。", self.q(&format!("切到 {alias}"))),
                PhoneLanguage::English => format!(
                    "Send {} to choose a conversation.",
                    self.q(&format!("switch to {alias}"))
                ),
            }),
            (None, None) => self.unknown_alias(),
        };
        self.say(context, &msg);
    }

    /// `/routes`: every destination still granted, with its key and mode.
    fn routes_text(&self) -> String {
        let gap = self.lang.state_gap();
        let mode = |managed: Option<Option<crate::codex::ToolPolicy>>, text: bool| {
            let kind = match managed {
                Some(tools) => self.managed_kind(tools),
                None => self.t("原会话权限", "own permissions"),
            };
            let reply = if text {
                self.t("状态和回答", "status + answer")
            } else {
                self.t("仅状态", "status only")
            };
            format!("{kind} · {reply}")
        };
        // Only what is still granted now: an expired grant's name is gone.
        let view = self.access.view();
        let mut rows: Vec<String> = self
            .routes
            .iter()
            .filter(|s| view.granted(s.config.grant()))
            .map(|s| {
                let managed = (s.config.mode == RouteMode::Managed).then_some(s.config.tools);
                let kind = mode(managed, s.config.allow_text_reply);
                let label = self.route_label(&s.config.alias);
                // The default chat has no alias to type.
                if config::valid_alias(&s.config.alias) {
                    format!("{label} ({}){gap}{kind}", s.config.alias)
                } else {
                    format!("{label}{gap}{kind}")
                }
            })
            .collect();
        rows.extend(
            self.projects
                .iter()
                .filter(|p| view.granted(p.grant()))
                .map(|p| {
                    format!(
                        "{} · {} ({}){gap}{}",
                        self.t("项目", "Project"),
                        self.project_label(&p.alias),
                        p.alias,
                        mode(None, p.allow_text_reply)
                    )
                }),
        );
        if self.dot.is_some() || self.events.is_some() {
            rows.push("Dot (/dot)".to_owned());
        }
        let msg = Message::head(self.t("可用的会话", "Routes"));
        if rows.is_empty() {
            msg.line(self.t("还没有授权任何会话。", "Nothing is granted yet."))
                .render()
        } else {
            msg.section(rows.join("\n")).render()
        }
    }
}
