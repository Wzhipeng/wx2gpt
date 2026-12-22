//! What each phone word does. Words that navigate pause forwarding when
//! they cannot be carried out; words that only report never change where
//! text goes.

use std::sync::Arc;

use crate::gateway::copy::{Message, PhoneLanguage};
use crate::gateway::intake::Arrival;
use crate::gateway::Gateway;

use super::{Intent, Malformed, Purpose};

impl Gateway {
    /// Phone words, after slash commands were ruled out.
    pub(in crate::gateway) fn handle_intent(
        self: &Arc<Self>,
        intent: Intent,
        context: String,
        a: Arrival,
    ) {
        match intent {
            Intent::Exit | Intent::Switch => {
                self.cancel_actions();
            }
            Intent::Find(_)
            | Intent::Once
            | Intent::Previous
            | Intent::Back
            | Intent::New
            | Intent::Rename
            | Intent::Dot
            | Intent::FollowUp
            | Intent::Recent
            | Intent::Pins
            | Intent::DotInbox => self.clear_media(),
            _ => {}
        }
        match intent {
            Intent::Switch => self.show_menu(Purpose::Switch, &context),
            Intent::Once => self.show_menu(Purpose::Once, &context),
            Intent::Find(query) => self.find(&query, context),
            Intent::Number(n) => self.choose_number(n, context, a),
            Intent::Next => self.turn_page(1, &context, a),
            Intent::PreviousPage => self.turn_page(-1, &context, a),
            Intent::Recent => self.show_recents(&context),
            Intent::Pin => self.pin_selection(&context),
            Intent::Pins => self.show_pins(&context),
            Intent::Unpin => self.unpin_selection(&context),
            Intent::Back => self.back(context, a),
            Intent::Cancel => self.cancel(&context),
            Intent::Exit => self.exit(&context),
            Intent::Previous => self.go_previous(&context),
            Intent::New => self.start_new(&context, a),
            Intent::Rename => self.ask_rename(&context),
            Intent::Confirm => self.confirm(context, a),
            Intent::Status => {
                let _ = self.reply(&context, &self.status_text());
            }
            Intent::Help => {
                let _ = self.reply(&context, &self.help_text());
            }
            Intent::Recover(n) => self.recover(n, context, a),
            Intent::Tasks => self.show_tasks(&context),
            Intent::Today => self.show_today(&context),
            Intent::Check => self.health_check(context),
            Intent::Pause => self.pause_dispatch(&context),
            Intent::Dot => self.dot_prompt(&context),
            Intent::DotInbox => self.show_inbox(&context),
            Intent::FollowUp => self.follow_up(&context, a),
            Intent::Changes(n) => self.send_changes(n, context, a),
            Intent::Deliver(text) => self.ask_for_delivery(text, context, a),
            // Answered in dispatch, which still has the original text.
            Intent::Approval { .. } => {}
            Intent::Literal(text) => self.plain(text, context, a),
            Intent::Malformed(m) => self.malformed(m, &context),
        }
    }

    pub(super) fn malformed(&self, m: Malformed, context: &str) {
        if m == Malformed::ApprovalCode {
            // Not navigation: where text goes stays as it is.
            return self.say(
                context,
                &self.not_sent(self.t(
                    "审批答复格式不对：请只发「同意 代码」或「拒绝 代码」（6 位）。没有转发。",
                    "Approval answer not understood: send only approve CODE or deny CODE (6 characters). Nothing was forwarded.",
                )),
            );
        }
        let literal = self.q(self.t("原文：", "literal:"));
        let msg = match m {
            Malformed::EmptyLiteral => self.not_sent(&match self.lang {
                PhoneLanguage::Chinese => format!("{literal}后面要有内容。"),
                PhoneLanguage::English => format!("Write the text after {literal}."),
            }),
            Malformed::SlashLiteral => self.not_sent(&match self.lang {
                PhoneLanguage::Chinese => format!("{literal}后面不能以 / 开头。"),
                PhoneLanguage::English => format!("The text after {literal} cannot start with /."),
            }),
            Malformed::EmptyFind => {
                Message::head(self.t("要切到哪里？", "Switch to what?")).line(match self.lang {
                    PhoneLanguage::Chinese => format!(
                        "例如发{}，或发{}看全部。",
                        self.q("切到 商城"),
                        self.q("切换")
                    ),
                    PhoneLanguage::English => format!(
                        "For example {}, or {} for all.",
                        self.q("switch to shop"),
                        self.q("switch")
                    ),
                })
            }
            Malformed::ApprovalCode => return,
            Malformed::EmptyDeliver => self.not_sent(&match self.lang {
                PhoneLanguage::Chinese => format!(
                    "{}后面写要交付什么，例如{}。",
                    self.q("验收"),
                    self.q("验收 截一张登录页的图")
                ),
                PhoneLanguage::English => format!(
                    "Say what to deliver, for example {}.",
                    self.q("deliver a screenshot of the login page")
                ),
            }),
        };
        self.refuse_navigation(msg, context);
    }
}
