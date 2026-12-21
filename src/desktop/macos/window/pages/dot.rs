//! Opt-in Dot setup through OpenAI MCP Events. Off by default, never set up
//! automatically, and the app never claims that the cloud side is connected:
//! each indicator only reflects what this Mac has actually observed.

use objc2::{sel, MainThreadOnly};
use objc2_app_kit::NSView;

use super::super::controls::{caption, card, rect, rule, text, text_height, tile, Action};
use super::super::layout::Layout;
use super::super::style::{self, Type};
use super::super::widgets::{self, Kind, Role};
use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Answer, Intent, Sheet, Tone};
use crate::desktop::macos::{tr, Controller};
use crate::desktop::worker::{DotReport, DotState, Probe};
use crate::desktop::{DotKeychain, Profile};
use crate::dot::events;
use crate::platform;

const ACTIVATION_MS: u64 = 10 * 60 * 1000;

/// Where a Dot step happens: Dot itself runs in the cloud; this Mac only
/// runs the event service and shows what it observed.
#[derive(Clone, Copy)]
enum Place {
    Mac,
    Cloud,
    WeChat,
}

impl Place {
    fn title(self) -> &'static str {
        match self {
            Place::Mac => say("On this Mac", "本机"),
            Place::Cloud => say("In your OpenAI workspace", "云端 · 你的 OpenAI 工作区"),
            Place::WeChat => say("In WeChat", "微信"),
        }
    }
}
pub(in crate::desktop::macos) const SERVER_COMMAND: &str =
    "/Applications/wx2gpt.app/Contents/MacOS/wx2gpt dot-events";

/// One indicator row: (done, title, detail). Each stage is shown only as
/// observed: a 2xx from Dot's endpoint is never shown as a working agent,
/// and an agent reply is not shown as a WeChat delivery.
fn indicators(
    meta: &Profile,
    running: bool,
    dot: DotReport,
) -> [(bool, &'static str, &'static str); 4] {
    let local = meta.dot_events && running && dot.state != DotState::Off;
    let verified = local && dot.state == DotState::Verified;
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
            verified,
            "Event subscription",
            match dot.state {
                _ if !meta.dot_events => "Off.",
                DotState::Verified if local => {
                    "Verified: the callback answered a signed challenge. Refresh within 24 hours."
                }
                DotState::Expired if local => "Expired. Subscribe again with a new code.",
                _ => "None yet. Subscribe to wx.requested with an activation code.",
            },
        ),
        (
            local && dot.cloud_replied,
            "Agent reply",
            if !meta.dot_events {
                "Off."
            } else if !local {
                "Starts with wx2gpt."
            } else if dot.probe == Probe::Ok {
                "The agent answered the test with wx_reply. Nothing went to WeChat."
            } else if dot.cloud_replied {
                "The agent answered a WeChat request with a matching wx_reply."
            } else if dot.probe == Probe::Failed {
                "The test was refused or got no reply in time. Check the tunnel with tunnel-client doctor and the subscription."
            } else if dot.probe == Probe::Sent || dot.awaiting {
                "Dot's endpoint accepted the request (2xx). Waiting for the agent's wx_reply; a 2xx alone does not show Dot works."
            } else {
                "Not tested yet. Choose Test Connection once the subscription is verified."
            },
        ),
        (
            local && dot.replied,
            "WeChat reply",
            if !meta.dot_events {
                "Off."
            } else if local && dot.replied {
                "WeChat accepted a Dot reply in this session. This does not show it was read."
            } else {
                "None yet. Send /dot TEXT in WeChat; you can paste text after /dot."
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
        if !meta.dot_events {
            if paired {
                buttons[0].setKeyEquivalent(&crate::desktop::macos::ns("\r"));
            }
            self.dot_setup(view, l, paired);
        } else {
            self.dot_status(view, l, meta, running, dot);
        }
    }

    /// Off: the next step and what setup needs, each step marked with
    /// where it happens.
    fn dot_setup(&self, view: &NSView, l: &Layout, paired: bool) {
        let mtm = self.mtm();
        let p = style::current();
        let steps = [
            (
                Place::Mac,
                if paired {
                    "Turn on Dot here. Nothing connects yet."
                } else {
                    "Pair WeChat first."
                },
            ),
            (
                Place::Cloud,
                "In your own OpenAI workspace tunnel, add the wx2gpt server command.",
            ),
            (
                Place::Cloud,
                "Subscribe to wx.requested with a one-time activation code from this page.",
            ),
        ];
        let full = l.body.w - 4.;
        let text_w = full - 66.;
        let heights: Vec<f64> = steps
            .iter()
            .map(|(_, step)| text_height(mtm, tr(step), Type::Body, text_w).max(18.) + 22.)
            .collect();
        let note =
            tr("Experimental. Needs an eligible workspace; wx2gpt cannot check the cloud side.");
        let note_h = text_height(mtm, note, Type::Caption, full).max(16.);
        let card_h = 44. + heights.iter().sum::<f64>() + 12.;
        let (doc, width) = self.scroll_area(view, l.body, card_h + 12. + note_h + 8.);
        let inner = width - 4.;
        let mut y = doc.frame().size.height;
        y -= card_h;
        card(&doc, rect(2., y, inner, card_h));
        caption(
            &doc,
            tr("Setup, about 5 minutes"),
            rect(20., y + card_h - 30., inner - 36., 18.),
        );
        let mut top = y + card_h - 44.;
        for (i, ((place, step), h)) in steps.iter().zip(&heights).enumerate() {
            text(
                &doc,
                &format!("{}", i + 1),
                rect(22., top - 24., 18., 22.),
                15.,
                0.4,
            )
            .setTextColor(Some(&style::color(p.accent)));
            widgets::label(
                &doc,
                place.title(),
                rect(48., top - 18., inner - 66., 16.),
                Type::Caption,
                p.accent,
            );
            widgets::wrapping(
                &doc,
                tr(step),
                rect(48., top - h, inner - 66., h - 20.),
                Type::Body,
                p.text,
                0,
            );
            top -= h;
        }
        y -= 12. + note_h;
        widgets::wrapping(
            &doc,
            note,
            rect(2., y, inner, note_h),
            Type::Caption,
            p.body,
            0,
        );
    }

    /// On: what this Mac has observed, one row per stage, then the
    /// excerpts switch. Rows wrap; in a narrow window buttons go below.
    fn dot_status(&self, view: &NSView, l: &Layout, meta: &Profile, running: bool, dot: DotReport) {
        let mtm = self.mtm();
        let p = style::current();
        let full = l.body.w - 4.;
        let button_w = 178.;
        let narrow = full < 600.;
        let text_w = if narrow {
            full - 82.
        } else {
            full - 66. - button_w - 30.
        };
        let live = running && dot.state != DotState::Off;
        let rows = indicators(meta, running, dot);
        let places = [Place::Mac, Place::Cloud, Place::Cloud, Place::WeChat];
        let has_button = |i: usize| i < 3;
        let heights: Vec<f64> = rows
            .iter()
            .enumerate()
            .map(|(i, (_, _, detail))| {
                let h = 34. + text_height(mtm, tr(detail), Type::Caption, text_w).max(16.) + 12.;
                let below = if narrow && has_button(i) { 42. } else { 0. };
                (h + below).max(58.)
            })
            .collect();
        let setup = tr("Setup: in your tunnel, add a stdio MCP server running the copied command, then subscribe to wx.requested by webhook with the activation code.");
        let setup_h = text_height(mtm, setup, Type::Body, full).max(18.);
        let excerpt_hint =
            tr("Up to 20 short excerpts in memory for 今日消息 and 追问. Cleared at midnight.");
        let excerpt_w = full - 66. - 70.;
        let excerpt_h =
            (34. + text_height(mtm, excerpt_hint, Type::Caption, excerpt_w).max(16.) + 12.)
                .max(58.);
        let card_h = heights.iter().sum::<f64>() + 16.;
        let doc_h = card_h + 14. + setup_h + 14. + excerpt_h + 4.;
        let (doc, width) = self.scroll_area(view, l.body, doc_h);
        let inner = width - 4.;
        let mut y = doc.frame().size.height - card_h;
        card(&doc, rect(2., y, inner, card_h));
        let mut top = y + card_h - 8.;
        for (i, (((done, title, detail), h), place)) in
            rows.iter().zip(&heights).zip(places).enumerate()
        {
            let (icon, role) = if *done {
                ("checkmark.circle.fill", Role::Accent)
            } else {
                ("circle.dashed", Role::Body)
            };
            if i > 0 {
                rule(&doc, rect(66., top, inner - 84., 1.));
            }
            tile(&doc, icon, 18., top - 47., role);
            text(
                &doc,
                &format!("{}  ·  {}", place.title(), tr(title)),
                rect(66., top - 30., text_w, 20.),
                13.5,
                0.26,
            );
            let dh = text_height(mtm, tr(detail), Type::Caption, text_w).max(16.);
            widgets::wrapping(
                &doc,
                tr(detail),
                rect(66., top - 34. - dh, text_w, dh),
                Type::Caption,
                p.body,
                0,
            );
            let frame = if narrow {
                rect(66., top - h + 10., button_w, 34.)
            } else {
                rect(inner - button_w - 16., top - 46., button_w, 34.)
            };
            match i {
                0 => {
                    let copy = self.styled_button(
                        &doc,
                        Kind::Link,
                        "Copy Server Command",
                        Some("doc.on.doc"),
                        sel!(copyDotCommand:),
                        frame,
                        true,
                    );
                    copy.setToolTip(Some(&objc2_foundation::NSString::from_str(SERVER_COMMAND)));
                }
                1 => {
                    // The next step until the subscription is verified.
                    let next = live && dot.state != DotState::Verified;
                    self.styled_button(
                        &doc,
                        if next { Kind::Primary } else { Kind::Secondary },
                        "Show Activation Code…",
                        Some("key"),
                        sel!(showDotCode:),
                        frame,
                        live,
                    );
                }
                2 => {
                    // One fixed test request; its answer never reaches WeChat.
                    let test = self.styled_button(
                        &doc,
                        Kind::Secondary,
                        "Test Connection",
                        Some("antenna.radiowaves.left.and.right"),
                        sel!(testDot:),
                        frame,
                        live && dot.state == DotState::Verified && dot.probe != Probe::Sent,
                    );
                    test.setToolTip(Some(&objc2_foundation::NSString::from_str(tr(
                        "Sends one fixed test request through the subscription. No WeChat message is involved.",
                    ))));
                }
                _ => {}
            }
            top -= h;
        }
        y -= 14. + setup_h;
        widgets::wrapping(
            &doc,
            setup,
            rect(2., y, inner, setup_h),
            Type::Body,
            p.body,
            0,
        );
        y -= 14. + excerpt_h;
        self.excerpts_row(
            &doc,
            rect(2., y, inner, excerpt_h),
            excerpt_hint,
            meta.dot_excerpts,
        );
    }

    /// The opt-in switch for 今日消息 and 追问, in its own card.
    fn excerpts_row(&self, doc: &NSView, area: objc2_foundation::NSRect, hint: &str, on: bool) {
        let p = style::current();
        let (x, y, w, h) = (
            area.origin.x,
            area.origin.y,
            area.size.width,
            area.size.height,
        );
        card(doc, area);
        let text_w = w - 66. - 70.;
        tile(doc, "tray.full", x + 16., y + h - 47., Role::Accent);
        let title = "Remember today's Dot messages";
        text(
            doc,
            tr(title),
            rect(x + 64., y + h - 30., text_w, 20.),
            13.5,
            0.26,
        );
        widgets::wrapping(
            doc,
            hint,
            rect(x + 64., y + 12., text_w, h - 46.),
            Type::Caption,
            p.body,
            0,
        );
        self.switch(
            doc,
            (x + w - 58., y + h / 2. - 12.),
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
        let sheet = if enable {
            Sheet::new(say("Turn on local Dot access?", "开启本机 Dot 接入？"))
                .subtitle(say("Cloud setup is separate.", "云端需另行配置。"))
                .callout(
                    Tone::Warning,
                    say(
                        "What you send to Dot goes to OpenAI as typed",
                        "发给 Dot 的内容会原样传到 OpenAI",
                    ),
                    say(
                        "Only messages sent with /dot or Menu › Dot.",
                        "仅限用 /dot 或「菜单 › Dot」发送的消息。",
                    ),
                )
                .fact(
                    say("This Mac", "本机"),
                    say(
                        "Accepts one wx.requested subscription from your OpenAI Tunnel",
                        "接受你的 OpenAI Tunnel 的一个 wx.requested 订阅",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(say("Turn On Local Access", "开启本机接入"), Intent::Grant)
        } else {
            Sheet::new(say("Turn off Dot?", "关闭 Dot？"))
                .callout(
                    Tone::Danger,
                    say(
                        "The subscription is deleted from this Mac",
                        "将删除本机订阅",
                    ),
                    say(
                        "Using Dot again needs a new code.",
                        "再次使用需要新的激活码。",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(
                    say("Turn Off and Clear", "关闭并清除订阅"),
                    Intent::Destructive,
                )
        };
        let was_running = self.worker_running();
        if self.review_sheet(sheet) != Answer::Primary {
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
        let sheet = if enable {
            Sheet::new(say(
                "Remember today’s Dot replies?",
                "记住今天的 Dot 回复？",
            ))
            .callout(
                Tone::Info,
                say("Kept in memory on this Mac only", "仅保存在本机内存"),
                say(
                    "Up to 20 excerpts for 今日消息 and 追问, cleared at midnight or on stop.",
                    "最多 20 条摘录，供「今日消息」「追问」使用，午夜或停止时清除。",
                ),
            )
            .safe(say("Cancel", "取消"))
            .primary(say("Remember Replies", "开始记住"), Intent::Grant)
        } else {
            Sheet::new(say("Stop remembering Dot replies?", "不再记住 Dot 回复？"))
                .callout(
                    Tone::Danger,
                    say("Excerpts are cleared now", "摘录将立即清空"),
                    say(
                        "今日消息 and 追问 will be empty.",
                        "「今日消息」「追问」将没有内容。",
                    ),
                )
                .safe(say("Cancel", "取消"))
                .primary(say("Turn Off and Clear", "关闭并清空"), Intent::Destructive)
        };
        self.change_access(&before, sheet, |store| store.set_dot_excerpts(enable));
    }

    /// Shows a one-time code. Only its digest reaches the worker; the code
    /// is never copied for you and is gone when the sheet closes.
    pub(in crate::desktop::macos) fn show_dot_code(&self) {
        if !self.worker_running() {
            self.inform(
                Tone::Info,
                say("Start wx2gpt first", "请先开始连接"),
                say(
                    "The running connection checks the code.",
                    "激活码需由运行中的连接验证。",
                ),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        let Ok(code) = platform::turn_code() else {
            self.inform(
                Tone::Warning,
                say("No code was created", "没有生成激活码"),
                say("This Mac could not create one.", "本机无法生成激活码。"),
                say("Try again in a moment.", "请稍后重试。"),
            );
            return;
        };
        let expires = platform::now_ms() + ACTIVATION_MS;
        let sent = self.core_mut().worker.as_mut().is_some_and(|w| {
            w.is_running() && w.send_activation(&events::activation_digest(&code), expires)
        });
        if !sent {
            self.inform(
                Tone::Warning,
                say("The code could not be used", "激活码无法使用"),
                say("The connection stopped first.", "连接已先停止。"),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        self.show(
            Sheet::new(say("Dot activation code", "Dot 激活码"))
                .subtitle(say(
                    "Enter as activation_code when subscribing to wx.requested.",
                    "订阅 wx.requested 时填为 activation_code。",
                ))
                .exact(say("Code", "激活码"), code)
                .fact(
                    say("Valid", "有效期"),
                    say(
                        "Once, 10 minutes; a new code cancels it",
                        "一次，10 分钟；获取新码即失效",
                    ),
                )
                .note(say(
                    "Not copied for you. Select it to copy.",
                    "不会自动拷贝，请选中后拷贝。",
                ))
                .safe(say("Done", "完成")),
        );
    }

    /// Test Connection: one fixed request through the live subscription;
    /// the page shows the agent's correlated answer, or that none came.
    pub(in crate::desktop::macos) fn test_dot(&self) {
        let sent = self
            .core_mut()
            .worker
            .as_mut()
            .is_some_and(|w| w.is_running() && w.send_probe());
        if !sent {
            self.inform(
                Tone::Info,
                say("Start wx2gpt first", "请先开始连接"),
                say(
                    "The running connection sends the test.",
                    "测试由运行中的连接发送。",
                ),
                say("Choose Start, then try again.", "点击「开始连接」后重试。"),
            );
            return;
        }
        self.refresh_menu(true);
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
