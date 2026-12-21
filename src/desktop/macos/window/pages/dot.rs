//! Opt-in Dot setup through OpenAI MCP Events. Off by default, never set up
//! automatically, and the app never claims that the cloud side is connected:
//! each indicator only reflects what this Mac has actually observed.

use objc2::sel;
use objc2_app_kit::NSView;

use super::super::controls::{caption, card, paragraph, rect, rule, text, tile, Action};
use super::super::layout::Layout;
use super::super::style;
use super::super::widgets::{Kind, Role};
use crate::desktop::macos::{tr, Controller};
use crate::desktop::worker::{DotReport, DotState};
use crate::desktop::{DotKeychain, Profile};
use crate::dot::events;
use crate::platform;

const ACTIVATION_MS: u64 = 10 * 60 * 1000;
pub(in crate::desktop::macos) const SERVER_COMMAND: &str =
    "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events";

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
    pub(in crate::desktop::macos) fn dot_page(
        &self,
        view: &NSView,
        l: &Layout,
        meta: &Profile,
        running: bool,
    ) {
        let paired = meta.binding.is_some();
        let dot = self
            .core()
            .worker
            .as_ref()
            .map(|w| w.dot())
            .unwrap_or_default();
        let hint = if meta.dot_events {
            "On. Only text you send with /dot or Menu → Dot reaches your Dot agent."
        } else {
            "Optional: send /dot TEXT in WeChat to reach your own Dot agent."
        };
        let buttons = self.header(
            view,
            l,
            tr("Dot"),
            tr(hint),
            &[Action {
                title: if meta.dot_events {
                    "Turn Off Dot…"
                } else {
                    "Turn On Dot…"
                },
                symbol: Some("power"),
                kind: if meta.dot_events {
                    Kind::Secondary
                } else {
                    Kind::Primary
                },
                action: sel!(toggleDotEvents:),
                enabled: paired,
            }],
        );
        let b = l.body;
        if !meta.dot_events {
            if paired {
                buttons[0].setKeyEquivalent(&crate::desktop::macos::ns("\r"));
            }
            // Off: the next step and what setup needs, nothing else.
            let steps = [
                if paired {
                    "Turn on Dot here. Nothing connects yet."
                } else {
                    "Pair WeChat first."
                },
                "In your own OpenAI workspace tunnel, add the wx2gpt server command.",
                "Subscribe to wx.requested with a one-time activation code from this page.",
            ];
            let card_h = 66. + 40. * steps.len() as f64;
            card(view, rect(b.x, b.top() - card_h, b.w, card_h));
            caption(
                view,
                tr("Setup, about 5 minutes"),
                rect(b.x + 18., b.top() - 30., b.w - 36., 18.),
            );
            for (i, step) in steps.iter().enumerate() {
                let y = b.top() - 72. - 40. * i as f64;
                text(
                    view,
                    &format!("{}", i + 1),
                    rect(b.x + 20., y + 2., 18., 22.),
                    15.,
                    0.4,
                )
                .setTextColor(Some(&style::color(style::current().accent)));
                paragraph(view, tr(step), rect(b.x + 46., y - 10., b.w - 66., 36.));
            }
            caption(
                view,
                tr("Experimental. Needs an eligible workspace; wx2gpt cannot check the cloud side."),
                rect(b.x, b.top() - card_h - 28., b.w, 18.),
            );
            return;
        }
        let row = 58.;
        let card_h = row * 3. + 16.;
        card(view, rect(b.x, b.top() - card_h, b.w, card_h));
        let button_w = 178.;
        let text_w = b.w - 66. - button_w - 30.;
        let live = running && dot.state != DotState::Off;
        for (i, (done, title, detail)) in indicators(meta, running, dot).into_iter().enumerate() {
            let y = b.top() - 8. - row * (i + 1) as f64;
            let (icon, role) = if done {
                ("checkmark.circle.fill", Role::Accent)
            } else {
                ("circle.dashed", Role::Body)
            };
            if i > 0 {
                rule(view, rect(b.x + 66., y + row, b.w - 84., 1.));
            }
            tile(view, icon, b.x + 18., y + 11., role);
            text(
                view,
                tr(title),
                rect(b.x + 66., y + 30., text_w, 20.),
                13.5,
                0.26,
            );
            caption(view, tr(detail), rect(b.x + 66., y + 10., text_w, 18.));
            let x = b.right() - button_w - 16.;
            match i {
                0 => {
                    let copy = self.styled_button(
                        view,
                        Kind::Link,
                        "Copy Server Command",
                        Some("doc.on.doc"),
                        sel!(copyDotCommand:),
                        rect(x, y + 12., button_w, 34.),
                        true,
                    );
                    copy.setToolTip(Some(&objc2_foundation::NSString::from_str(SERVER_COMMAND)));
                }
                1 => {
                    // The next step until the subscription is verified.
                    let next = live && dot.state != DotState::Verified;
                    self.styled_button(
                        view,
                        if next { Kind::Primary } else { Kind::Secondary },
                        "Show Activation Code…",
                        Some("key"),
                        sel!(showDotCode:),
                        rect(x, y + 12., button_w, 34.),
                        live,
                    );
                }
                _ => {}
            }
        }
        paragraph(
            view,
            tr("Setup: in your tunnel, add a stdio MCP server that runs the copied command, then subscribe to wx.requested with webhook delivery and the activation code. Dot answers each request once."),
            rect(b.x, b.top() - card_h - 70., b.w, 58.),
        );
        self.excerpts_row(view, l, card_h + 82., meta.dot_excerpts);
    }

    /// The opt-in switch for 今日消息 and 追问, in its own card.
    fn excerpts_row(&self, view: &NSView, l: &Layout, below: f64, on: bool) {
        let b = l.body;
        let row = 58.;
        let y = b.top() - below - row;
        card(view, rect(b.x, y, b.w, row));
        let text_w = b.w - 66. - 70.;
        tile(view, "tray.full", b.x + 18., y + 11., Role::Accent);
        let title = "Remember today's Dot messages";
        text(
            view,
            tr(title),
            rect(b.x + 66., y + 30., text_w, 20.),
            13.5,
            0.26,
        );
        caption(
            view,
            tr("Up to 20 short excerpts in memory for 今日消息 and 追问. Cleared at midnight."),
            rect(b.x + 66., y + 10., text_w, 18.),
        );
        self.switch(
            view,
            (b.right() - 60., y + 17.),
            title,
            sel!(toggleDotExcerpts:),
            true,
            on,
        );
    }

    pub(in crate::desktop::macos) fn toggle_dot_events(&self) {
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
        let was_running = self.worker_running();
        let mut body = tr(body).to_owned();
        if was_running {
            body.push_str("\n\n");
            body.push_str(tr(
                "Continuing reconnects WeChat, clears /use and may interrupt pending replies.",
            ));
        }
        if !self.alert(title, &body, true) {
            // Cancel keeps the running session as it is.
            self.refresh_menu(true);
            return;
        }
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

    /// Opt-in memory of today's Dot messages for 今日消息 and 追问.
    pub(in crate::desktop::macos) fn toggle_dot_excerpts(&self) {
        let before = self.meta();
        if before.binding.is_none() || !before.dot_events {
            return;
        }
        let enable = !before.dot_excerpts;
        let (title, body) = if enable {
            (
                "Remember today's Dot messages?",
                "wx2gpt keeps up to 20 short excerpts of Dot replies in memory, on this Mac only, so you can read them again with 今日消息 and ask a follow-up with 追问. They are cleared at midnight, when the clock or time zone changes, and when wx2gpt stops.",
            )
        } else {
            (
                "Stop remembering Dot messages?",
                "Excerpts kept in memory are cleared now.",
            )
        };
        self.change_access(&before, title, tr(body), |store| {
            store.set_dot_excerpts(enable)
        });
    }

    /// Shows a one-time code. Only its digest reaches the worker.
    pub(in crate::desktop::macos) fn show_dot_code(&self) {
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

    pub(in crate::desktop::macos) fn copy_dot_command(&self) {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        board.setString_forType(&crate::desktop::macos::ns(SERVER_COMMAND), unsafe {
            NSPasteboardTypeString
        });
    }
}
