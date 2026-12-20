//! Opt-in Dot setup through OpenAI MCP Events. Off by default, never set up
//! automatically, and the app never claims that the cloud side is connected:
//! each indicator only reflects what this Mac has actually observed.

use objc2::sel;
use objc2_app_kit::{NSColor, NSView};

use super::window::{caption, card, paragraph, rect, rule, text, tile};
use super::{tr, Controller};
use crate::desktop::worker::{DotReport, DotState};
use crate::desktop::{DotKeychain, Profile};
use crate::dot::events;
use crate::platform;

const ACTIVATION_MS: u64 = 10 * 60 * 1000;
pub(super) const SERVER_COMMAND: &str = "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events";

/// One indicator row: (done, title, detail).
fn indicators(
    meta: &Profile,
    running: bool,
    dot: DotReport,
) -> [(bool, &'static str, &'static str); 3] {
    let local = meta.dot_events && running && dot.state != DotState::Off;
    [
        (
            local,
            "Local event service",
            if !meta.dot_events {
                "Off. Use Turn On Dot above."
            } else if local {
                "Running inside wx2gpt on this Mac."
            } else {
                "Starts with wx2gpt. Choose Start."
            },
        ),
        (
            local && dot.state == DotState::Verified,
            "Event subscription",
            match dot.state {
                _ if !meta.dot_events => "Off.",
                DotState::Verified if local => {
                    "Verified: the callback answered a signed challenge."
                }
                DotState::Expired if local => "Expired. Subscribe again with a new code.",
                _ => "None yet. Subscribe to wx.requested with an activation code.",
            },
        ),
        (
            local && dot.replied,
            "WeChat reply",
            if !meta.dot_events {
                "Off."
            } else if local && dot.awaiting {
                "The callback accepted a request. No reply yet."
            } else if local && dot.replied {
                "WeChat accepted a Dot reply in this session. This does not show it was read."
            } else {
                "None yet. Send /dot TEXT in WeChat to test."
            },
        ),
    ]
}

impl Controller {
    pub(super) fn dot_page(&self, view: &NSView, meta: &Profile, running: bool) {
        let paired = meta.binding.is_some();
        let dot = self
            .core()
            .worker
            .as_ref()
            .map(|w| w.dot())
            .unwrap_or_default();
        text(
            view,
            tr("Dot from WeChat"),
            rect(28., 336., 330., 28.),
            19.,
            0.34,
        );
        let toggle = self.button(
            view,
            if meta.dot_events {
                "Turn Off Dot…"
            } else {
                "Turn On Dot…"
            },
            sel!(toggleDotEvents:),
            rect(463., 333., 172., 35.),
            paired,
        );
        if !meta.dot_events {
            toggle.setKeyEquivalent(&super::ns("\r"));
        }
        paragraph(
            view,
            tr("Experimental and optional. Needs an eligible workspace with your own MCP Events and secure tunnel setup. wx2gpt cannot check the cloud side."),
            rect(29., 291., BODY_TEXT, 40.),
        );
        card(view, rect(28., 132., BODY_CARD, 158.));
        for (i, (done, title, detail)) in indicators(meta, running, dot).into_iter().enumerate() {
            let y = 238. - 50. * i as f64;
            let (icon, tint) = if done {
                ("checkmark.circle.fill", NSColor::systemGreenColor())
            } else {
                ("circle.dashed", NSColor::secondaryLabelColor())
            };
            tile(view, icon, 46., y + 2., &tint);
            text(view, tr(title), rect(97., y + 20., 300., 21.), 14., 0.26);
            caption(view, tr(detail), rect(97., y, 350., 19.));
            if i < 2 {
                rule(view, rect(95., y - 6., 513., 1.));
            }
        }
        self.button(
            view,
            "Show Activation Code…",
            sel!(showDotCode:),
            rect(458., 194., 160., 30.),
            meta.dot_events && running && dot.state != DotState::Off,
        );
        paragraph(
            view,
            tr("Setup: in your tunnel, add a stdio MCP server that runs the command below, then subscribe to wx.requested with webhook delivery and the activation code. Dot only gets text you send with /dot or Menu → Dot, exactly as typed, and can answer each request once."),
            rect(29., 76., BODY_TEXT, 54.),
        );
        let copy = self.button(
            view,
            "Copy Server Command",
            sel!(copyDotCommand:),
            rect(23., 42., 200., 30.),
            meta.dot_events,
        );
        copy.setToolTip(Some(&super::ns(SERVER_COMMAND)));
    }

    pub(super) fn toggle_dot_events(&self) {
        let meta = self.meta();
        if meta.binding.is_none() {
            return;
        }
        let enable = !meta.dot_events;
        let (title, body) = if enable {
            (
                "Turn on Dot?",
                "wx2gpt will accept one webhook subscription for wx.requested from your own OpenAI Tunnel, after you enter a one-time activation code. Only text you send with /dot or Menu → Dot goes to Dot, exactly as typed, to OpenAI hosts only. Dot can reply once per request to the sender. Nothing is set up in the cloud for you.",
            )
        } else {
            (
                "Turn off Dot?",
                "wx2gpt will stop the event service, forget the subscription and delete its signing secret from the Keychain.",
            )
        };
        if !self.alert(title, body, true) {
            return;
        }
        let was_running = self.worker_running();
        if was_running {
            self.stop_worker();
        }
        let mut r = self.core().desktop.set_dot_events(enable);
        if r.is_ok() && !enable {
            r = events::purge(self.core().desktop.dir(), &DotKeychain, None);
        }
        self.report(r);
        if was_running {
            self.start_worker();
        } else {
            self.refresh_menu(true);
        }
    }

    /// Shows a one-time code. Only its digest reaches the worker.
    pub(super) fn show_dot_code(&self) {
        let Ok(code) = platform::turn_code() else {
            self.alert("wx2gpt", "Could not create a code.", false);
            return;
        };
        let expires = platform::now_ms() + ACTIVATION_MS;
        let sent = self.core_mut().worker.as_mut().is_some_and(|w| {
            w.is_running() && w.send_activation(&events::activation_digest(&code), expires)
        });
        if !sent {
            self.alert("wx2gpt", "Start wx2gpt first, then try again.", false);
            return;
        }
        let info = format!(
            "{code}\n\n{}",
            tr("Enter this as activation_code when you subscribe to wx.requested. It works once, for 10 minutes. Showing a new code cancels this one.")
        );
        self.alert(tr("Dot activation code"), &info, false);
    }

    pub(super) fn copy_dot_command(&self) {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        board.setString_forType(&super::ns(SERVER_COMMAND), unsafe {
            NSPasteboardTypeString
        });
    }
}

const BODY_CARD: f64 = 602.;
const BODY_TEXT: f64 = 602.;
