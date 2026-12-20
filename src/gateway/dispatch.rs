//! Route selection, owner commands and per-route admission.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, SystemTime};

use crate::gateway::commands::{self, Command};
use crate::gateway::config::RouteMode;
use crate::platform::{self, lock};
use crate::wechat::{self, Delivery, Inbound};

use super::{BusyGuard, Gateway, RouteSlot};

pub(super) const SELECTION_TTL: Duration = Duration::from_secs(15 * 60);

/// Plain-text target: an unexpired explicit `/use` selection, else the
/// configured default (desktop "safe" route only). Expired selections clear.
pub(super) fn plain_target(
    selection: &mut Option<(String, SystemTime)>,
    default: Option<&str>,
    now: SystemTime,
) -> Option<String> {
    match selection {
        // Wall time includes sleep on macOS. A backwards clock jump clears the selection.
        Some((alias, since))
            if now
                .duration_since(*since)
                .is_ok_and(|age| age < SELECTION_TTL) =>
        {
            return Some(alias.clone())
        }
        Some(_) => *selection = None,
        None => {}
    }
    default.map(str::to_owned)
}

impl Gateway {
    pub(super) fn dispatch(self: &Arc<Self>, message: Inbound) {
        println!("INBOUND");
        if !wechat::fresh(message.create_ms, platform::now_ms(), 0) {
            // A slow send or sleep may have aged messages already in the queue.
            *lock(&self.selection) = None;
            return;
        }
        let context = message.context;
        if message.oversize {
            *lock(&self.selection) = None;
            self.say(
                &context,
                &format!(
                    "Message too long; the limit is {} bytes.",
                    wechat::MAX_INBOUND_TEXT
                ),
            );
            return;
        }
        let command = commands::parse(&message.text);
        // Never carry a previous project's permissions through a failed switch.
        if matches!(
            command,
            Command::Use(_) | Command::Leave | Command::Usage(_) | Command::Unknown
        ) {
            *lock(&self.selection) = None;
        }
        match command {
            Command::Plain => {
                let target = plain_target(
                    &mut lock(&self.selection),
                    self.default_alias.as_deref(),
                    SystemTime::now(),
                );
                match target.and_then(|a| self.slot(&a)) {
                    Some(s) => self.ask(s, message.text.trim().to_owned(), context),
                    None => self.say(
                        &context,
                        "No route selected. Use /use ALIAS or /ask ALIAS TEXT; send /help.",
                    ),
                }
            }
            Command::Use(alias) => match self.slot(&alias) {
                Some(s) => {
                    let warning = match s.config.mode {
                        RouteMode::Existing => " This is an existing Codex conversation: it runs with its ORIGINAL tool and write permissions.",
                        RouteMode::Managed => " This is a managed read-only route.",
                    };
                    let delivery = self.reply(
                        &context,
                        &format!("Plain text now goes to [{alias}] for 15 minutes. /leave to stop.{warning}"),
                    );
                    if delivery == Delivery::Confirmed {
                        *lock(&self.selection) = Some((alias, SystemTime::now()));
                    }
                }
                None => {
                    self.say(&context, "Unknown alias. Selection cleared. Send /routes.");
                }
            },
            Command::Leave => {
                let msg = match &self.default_alias {
                    Some(d) => format!("Selection cleared. Plain text goes to [{d}]."),
                    None => "Selection cleared. Plain text is not forwarded.".to_owned(),
                };
                self.say(&context, &msg);
            }
            Command::Unknown => self.say(&context, "Unknown command. Send /help."),
            Command::Usage(u) => self.say(&context, u),
            Command::Help if self.dot.is_some() => self.say(
                &context,
                &format!("{}\n{}", commands::HELP, commands::DOT_HELP),
            ),
            Command::Help => self.say(&context, commands::HELP),
            Command::Routes => self.say(&context, &self.routes_text()),
            Command::Status(None) => {
                let text = if self.routes.is_empty() {
                    self.routes_text()
                } else {
                    self.routes
                        .iter()
                        .map(|s| status_line(s))
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                self.say(&context, &text);
            }
            Command::Status(Some(alias)) => match self.slot(&alias) {
                Some(s) => self.say(&context, &status_line(&s)),
                None => self.say(&context, "Unknown alias. Send /routes."),
            },
            Command::Ask { alias, text } => match self.slot(&alias) {
                Some(s) => self.ask(s, text, context),
                None => self.say(&context, "Unknown alias. Send /routes."),
            },
            Command::Steer { alias, code, text } => {
                self.control(&alias, &code, Some(text), context)
            }
            Command::Stop { alias, code } => self.control(&alias, &code, None, context),
            Command::Dot(text) => self.dot_enqueue(text, context),
        }
    }

    fn routes_text(&self) -> String {
        if self.routes.is_empty() && self.dot.is_none() {
            return "No routes configured.".into();
        }
        let mut out = String::from("Routes:");
        if let Some(default) = self.default_alias.as_deref() {
            let active = plain_target(&mut lock(&self.selection), Some(default), SystemTime::now());
            if let Some(alias) = active {
                out.push_str(&format!(
                    "\nPlain text goes to [{alias}]. /leave returns to [{default}]."
                ));
            }
            out.push_str("\nSend /use ALIAS to select a conversation for 15 minutes.");
        }
        for s in &self.routes {
            let kind = match s.config.mode {
                RouteMode::Managed => "managed, read-only",
                RouteMode::Existing => "existing conversation",
            };
            let replies = if s.config.allow_text_reply {
                "text replies"
            } else {
                "status only"
            };
            out.push_str(&format!("\n- {} ({kind}, {replies})", s.config.alias));
        }
        if self.dot.is_some() {
            out.push_str("\n- /dot is enabled");
        }
        out
    }

    fn ask(self: &Arc<Self>, slot: Arc<RouteSlot>, text: String, context: String) {
        {
            let mut runtime = lock(&slot.runtime);
            if runtime.busy {
                drop(runtime);
                self.say(
                    &context,
                    &format!(
                        "[{}] busy with a pending request; try later.",
                        slot.config.alias
                    ),
                );
                return;
            }
            runtime.busy = true;
        }
        let gateway = self.clone();
        thread::spawn(move || {
            let _guard = BusyGuard(slot.clone());
            let outcome = match slot.config.mode {
                RouteMode::Existing => gateway.run_existing(&slot, &text, &context),
                RouteMode::Managed => gateway.run_managed(&slot, &text, &context),
            };
            gateway.say(&context, &format!("[{}] {outcome}", slot.config.alias));
        });
    }

    fn dot_enqueue(&self, text: String, context: String) {
        let Some(hub) = &self.dot else {
            self.say(&context, "[dot] No local agent connected. Cloud Dot is not connected through wx2gpt. Send /projects for available conversations.");
            return;
        };
        match hub.enqueue(text, context.clone(), platform::now_ms()) {
            Ok(_) => self.say(
                &context,
                "[dot] queued for the local Dot agent; expires in 10 minutes.",
            ),
            Err(e) => self.say(&context, &format!("[dot] {e}")),
        }
    }

    pub(super) fn sweep_dot(&self) {
        if let Some(hub) = &self.dot {
            for context in hub.expire(platform::now_ms()) {
                self.say(&context, "[dot] expired without a reply.");
            }
        }
    }
}

fn status_line(slot: &RouteSlot) -> String {
    let runtime = lock(&slot.runtime);
    let alias = &slot.config.alias;
    match slot.config.mode {
        // The bridge cannot see what the desktop conversation is doing.
        RouteMode::Existing => {
            let bridge = if runtime.busy {
                "pending request"
            } else {
                "available"
            };
            format!("{alias}: existing, bridge {bridge}; desktop activity unknown")
        }
        RouteMode::Managed => {
            let state = match (&runtime.active, runtime.busy) {
                (Some(a), _) => format!("running turn {}", a.code),
                (None, true) => "starting".to_owned(),
                (None, false) => "idle".to_owned(),
            };
            let session = if runtime
                .session
                .as_ref()
                .is_some_and(|s| !s.connection.is_closed())
            {
                "session live"
            } else {
                "no session"
            };
            format!("{alias}: managed, {session}, {state}")
        }
    }
}
