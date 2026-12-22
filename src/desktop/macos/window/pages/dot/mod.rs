//! Dot: a guided setup instead of diagnostics. The page shows the one next
//! step with its main action, then what is ready and what is missing, each
//! only as this Mac observed it. Off by default and never set up by itself.

mod copy;

use objc2::{sel, MainThreadOnly};
use objc2_app_kit::NSView;
use objc2_foundation::NSRect;

use super::super::controls::{
    button_width, caption, card, rect, rule, symbol, text, text_height, Action,
};
use super::super::layout::Layout;
use super::super::style::{self, Type};
use super::super::widgets::{self, Kind};
use crate::desktop::dot_setup::{self, CloudLink, Item, Mark, Step};
use crate::desktop::macos::localization::say;
use crate::desktop::macos::Controller;
use crate::desktop::worker::Health;
use crate::desktop::Profile;

const PAD: f64 = 20.;
const BUTTON_H: f64 = 34.;
const GAP: f64 = 10.;

/// Places buttons of `widths` left to right in rows no wider than `max`:
/// each one's (row, x).
fn flow(widths: &[f64], max: f64) -> Vec<(usize, f64)> {
    let mut row = 0;
    let mut x = 0.;
    widths
        .iter()
        .map(|w| {
            if x > 0. && x + w > max {
                row += 1;
                x = 0.;
            }
            let at = (row, x);
            x += w + GAP;
            at
        })
        .collect()
}

fn rows_of(placed: &[(usize, f64)]) -> usize {
    placed.last().map_or(0, |(row, _)| row + 1)
}

impl Controller {
    pub(in crate::desktop::macos) fn dot_page(
        &self,
        view: &NSView,
        l: &Layout,
        meta: &Profile,
        _running: bool,
    ) {
        let mtm = self.mtm();
        let p = style::current();
        let facts = self.dot_facts(meta);
        let step = dot_setup::next(&facts);
        let minutes = self.core().dot.code_minutes_left();
        let online = self.health() == Some(Health::Online);
        let header_actions: Vec<Action> = if meta.dot_events {
            vec![Action {
                title: say("Turn Off Dot…", "关闭 Dot…"),
                symbol: Some("power"),
                kind: Kind::Secondary,
                action: sel!(toggleDotEvents:),
                enabled: true,
            }]
        } else {
            Vec::new()
        };
        self.header(
            view,
            l,
            "Dot",
            if matches!(step, Step::Ready | Step::TryWeChat) {
                say(
                    "Replies stay in WeChat. Find delivery status in your Dot’s Activity.",
                    "Dot 已连接。微信里看问答，Dot 头像下的「活动」里看送达状态。",
                )
            } else if meta.dot_events {
                say(
                    "Finish setup to ask Dot questions from WeChat.",
                    "连接后，你可以直接在微信里向 Dot 提问。",
                )
            } else {
                say(
                    "Optional. Ask your own Dot in ChatGPT from WeChat.",
                    "在微信里和 Dot 对话。",
                )
            },
            &header_actions,
        );

        // Measure first: the scroll area needs the whole height.
        let (scroll, width) = self.scroll_frame(l.body);
        let full = width - 4.;
        let tw = full - 2. * PAD;
        let next = if step == Step::TestFailed {
            let state = self
                .core()
                .worker
                .as_ref()
                .map(|w| w.dot().reconnect)
                .unwrap_or_default();
            copy::recovery(state)
        } else {
            copy::next(step, minutes)
        };
        let title_h = text_height(mtm, next.title, Type::Name, tw).max(20.);
        let body_h = text_height(mtm, &next.body, Type::Body, tw);
        let help_h = next
            .help
            .map_or(0., |h| 8. + text_height(mtm, h, Type::Caption, tw));
        let widths: Vec<f64> = next
            .actions
            .iter()
            .map(|a| button_width(a.title, a.symbol.is_some()).min(tw))
            .collect();
        let placed = flow(&widths, tw);
        let button_rows = rows_of(&placed) as f64;
        let command_h = if next.command.is_some() {
            12. + BUTTON_H
        } else {
            0.
        };
        let buttons_h = if button_rows > 0. {
            16. + button_rows * (BUTTON_H + GAP) - GAP
        } else {
            0.
        };
        let next_h = PAD + 18. + 6. + title_h + 8. + body_h + help_h + command_h + buttons_h + PAD;

        let marks: Vec<_> = dot_setup::checklist(&facts)
            .into_iter()
            .map(|(item, mark)| match (item, mark) {
                (Item::WeChat, Mark::Done) if !online => (item, Mark::Now),
                _ => (item, mark),
            })
            .filter(|(_, mark)| *mark != Mark::Todo)
            .collect();
        let lines: Vec<(&str, String)> = marks
            .iter()
            .map(|(item, mark)| copy::row(*item, *mark, &facts, online, minutes))
            .collect();
        let detail_w = full - 62. - PAD;
        let row_heights: Vec<f64> = lines
            .iter()
            .map(|(_, detail)| {
                (24. + text_height(mtm, detail, Type::Caption, detail_w).max(16.) + 10.).max(46.)
            })
            .collect();
        let list_h = PAD + 18. + 4. + row_heights.iter().sum::<f64>() + 8.;

        let excerpts_h = if meta.dot_events { 14. + 70. } else { 0. };
        let links = self.dot_links(meta, &facts);
        let link_widths: Vec<f64> = links
            .iter()
            .map(|a| button_width(a.title, a.symbol.is_some()).min(full))
            .collect();
        let link_places = flow(&link_widths, full);
        let link_h = match rows_of(&link_places) {
            0 => 0.,
            rows => 14. + rows as f64 * (BUTTON_H + GAP) - GAP,
        };
        let status_h = if marks.is_empty() { 0. } else { 14. + list_h };
        let doc_h = next_h + status_h + excerpts_h + link_h + 4.;
        let doc = self.scroll_document(view, scroll, l.body, width, doc_h);
        let inner = full;
        let mut y = doc.frame().size.height;

        // The next step.
        y -= next_h;
        card(&doc, rect(2., y, inner, next_h));
        let mut top = y + next_h - PAD;
        widgets::label(
            &doc,
            copy::stage(step),
            rect(2. + PAD, top - 16., tw, 16.),
            Type::Caption,
            p.accent,
        );
        top -= 18. + 6.;
        widgets::wrapping(
            &doc,
            next.title,
            rect(2. + PAD, top - title_h, tw, title_h),
            Type::Name,
            p.text,
            0,
        );
        top -= title_h + 8.;
        widgets::wrapping(
            &doc,
            &next.body,
            rect(2. + PAD, top - body_h, tw, body_h),
            Type::Body,
            p.body,
            0,
        );
        top -= body_h;
        if let Some(help) = next.help {
            top -= help_h;
            widgets::wrapping(
                &doc,
                help,
                rect(2. + PAD, top, tw, help_h - 8.),
                Type::Caption,
                p.body,
                0,
            );
        }
        if let Some(command) = &next.command {
            top -= 12. + BUTTON_H;
            let w = (button_width(command, true) + 20.).min(tw);
            self.command(&doc, command, rect(2. + PAD, top, w, BUTTON_H));
        }
        if !placed.is_empty() {
            top -= 16.;
            for ((a, w), (row, x)) in next.actions.iter().zip(&widths).zip(&placed) {
                let by = top - BUTTON_H - *row as f64 * (BUTTON_H + GAP);
                let button = self.action_button(&doc, a, rect(2. + PAD + x, by, *w, BUTTON_H));
                if a.kind == Kind::Primary {
                    button.setKeyEquivalent(&crate::desktop::macos::ns("\r"));
                }
            }
        }

        // Show observed progress only. Future steps belong in the guide.
        if !marks.is_empty() {
            y -= status_h;
            card(&doc, rect(2., y, inner, list_h));
            let mut top = y + list_h - PAD;
            caption(
                &doc,
                say("Connection status", "连接状态"),
                rect(2. + PAD, top - 16., tw, 16.),
            );
            top -= 18. + 4.;
            for (i, (((_, mark), (title, detail)), h)) in
                marks.iter().zip(&lines).zip(&row_heights).enumerate()
            {
                if i > 0 {
                    rule(&doc, rect(2. + 54., top, inner - 54. - PAD, 1.));
                }
                let (icon, tint) = match mark {
                    Mark::Done => ("checkmark.circle.fill", p.accent),
                    Mark::Now => ("clock", p.accent),
                    Mark::Problem => ("exclamationmark.triangle.fill", p.warning),
                    Mark::Todo => ("circle", p.body),
                };
                symbol(
                    &doc,
                    icon,
                    rect(2. + PAD, top - 30., 20., 20.),
                    15.,
                    &style::color(tint),
                );
                text(
                    &doc,
                    title,
                    rect(2. + 54., top - 26., detail_w, 18.),
                    13.,
                    0.26,
                );
                let dh = h - 34.;
                widgets::wrapping(
                    &doc,
                    detail,
                    rect(2. + 54., top - 28. - dh, detail_w, dh),
                    Type::Caption,
                    p.body,
                    0,
                );
                top -= h;
            }
        }

        if meta.dot_events {
            y -= 14. + 70.;
            self.excerpts_row(&doc, rect(2., y, inner, 70.), meta.dot_excerpts);
        }
        let top = y - 14.;
        for ((a, w), (row, x)) in links.iter().zip(&link_widths).zip(&link_places) {
            let by = top - BUTTON_H - *row as f64 * (BUTTON_H + GAP);
            self.action_button(&doc, a, rect(2. + x, by, *w, BUTTON_H));
        }
    }

    /// Less common choices under the page: the own-tunnel path for earlier
    /// setups and disconnecting cloud access.
    fn dot_links(&self, meta: &Profile, facts: &dot_setup::Facts) -> Vec<Action> {
        let link = |title, symbol, action| Action {
            title,
            symbol: Some(symbol),
            kind: Kind::Link,
            action,
            enabled: true,
        };
        if !meta.dot_events {
            return Vec::new();
        }
        let mut links = Vec::new();
        if dot_setup::next(facts) == Step::SetUpCloud {
            links.push(link(
                say("Advanced: Use My Own Tunnel…", "高级设置 · 自行管理隧道…"),
                "point.3.connected.trianglepath.dotted",
                sel!(useOwnTunnel:),
            ));
        }
        if facts.cloud == CloudLink::Own {
            links.push(link(
                say("Server Command…", "服务器命令…"),
                "terminal",
                sel!(useOwnTunnel:),
            ));
        }
        if meta.dot_cloud.is_some() {
            links.push(link(
                say("Disconnect Cloud Access…", "断开云端连接…"),
                "xmark.circle",
                sel!(disconnectDotCloud:),
            ));
        }
        links
    }

    /// The opt-in switch for 今日消息 and 追问, in its own card.
    fn excerpts_row(&self, doc: &NSView, area: NSRect, on: bool) {
        let p = style::current();
        let (x, y, w, h) = (
            area.origin.x,
            area.origin.y,
            area.size.width,
            area.size.height,
        );
        card(doc, area);
        let text_w = w - PAD - 80.;
        let title = say("Remember today's Dot messages", "记住今天的 Dot 消息");
        text(
            doc,
            title,
            rect(x + PAD, y + h - 30., text_w, 18.),
            13.,
            0.26,
        );
        widgets::wrapping(
            doc,
            say(
                "Up to 20 short excerpts in memory for 今日消息 and 追问. Cleared at midnight.",
                "最多 20 条摘要仅存于内存，供「今日消息」「追问」使用，午夜清空。",
            ),
            rect(x + PAD, y + 10., text_w, h - 42.),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_wrap_into_rows_that_fit() {
        assert_eq!(flow(&[100., 100.], 400.), vec![(0, 0.), (0, 110.)]);
        assert_eq!(
            flow(&[200., 200., 50.], 300.),
            vec![(0, 0.), (1, 0.), (1, 210.)]
        );
        // Too wide alone still gets its own row.
        assert_eq!(flow(&[500.], 300.), vec![(0, 0.)]);
        assert_eq!(rows_of(&flow(&[], 300.)), 0);
    }
}
