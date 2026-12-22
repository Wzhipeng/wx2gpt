//! Conversations: the read-only safe chat, then every shared chat and
//! project in one bounded, searchable list. Each row names its kind and
//! reply mode in text, offers the phone command to copy, and a quiet revoke
//! that always reaches the grant the row shows.

pub(in crate::desktop::macos) mod rows;

use objc2::rc::Retained;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSView, NSWorkspace};
use objc2_foundation::{NSString, NSURL};

use super::super::controls::{button_width, card, rect, rule, tile, Action};
use super::super::layout::{self, Frame, Layout, ROW};
use super::super::style::{self, Type};
use super::super::widgets::{self, surface, Button, Fill, Kind, Role};
use crate::desktop::macos::access::grant_options::ends_note;
use crate::desktop::macos::access::replies::level_name;
use crate::desktop::macos::app::readiness::Status;
use crate::desktop::macos::localization::{hits, say};
use crate::desktop::macos::settings::chat;
use crate::desktop::macos::{ns, tr, Controller};
use crate::desktop::{ChatMode, Profile, ReplyLevel};
use rows::{Counts, Row, Scope};

/// Height of a group heading inside the list.
const GROUP: f64 = 32.;
/// The column titles above the list.
const COLUMNS: f64 = 34.;
/// The safe chat banner.
const BANNER: f64 = 54.;

fn status_hint(status: &str, ready: bool, check: Status, shared: bool) -> &'static str {
    match status {
        "Offline (retrying)" => "Check the network. wx2gpt keeps retrying.",
        "WeChat binding revoked" => "Your binding expired. Forget it in Settings, then pair again.",
        "Waiting for Keychain" => {
            "Check for a macOS prompt for wx2gpt. Enter your password only in the system dialog."
        }
        "Keychain unavailable" => "Unlock the login keychain and retry, or pair again.",
        "Connection locked" => {
            "Quit any other gateway using this bot and check the desktop folder permissions."
        }
        "Folder unavailable" => "Restore the project folder, or remove its chat, then reconnect.",
        "Settings changed elsewhere" => {
            "Access changed, so sending stopped. Choose Start to reconnect."
        }
        "Stopped after an error" => {
            "Check Keychain, project folders and other bot connections, then choose Reconnect."
        }
        "Starting..." => "Waiting for WeChat. The first connection may take up to 45 seconds.",
        "Stopped" => "Start, then send /menu in WeChat.",
        _ if !ready => check.guidance(),
        _ if !shared => {
            "Send menu to ClawBot for the numbered menu, or /ask safe Reply OK to test."
        }
        _ => "Send menu in WeChat to choose a chat. Click a command to copy a shortcut.",
    }
}

/// States where reconnecting now is a useful next step.
fn troubled(status: &str) -> bool {
    matches!(
        status,
        "Offline (retrying)"
            | "Stopped after an error"
            | "Keychain unavailable"
            | "Connection locked"
            | "Folder unavailable"
            | "Settings changed elsewhere"
    )
}

fn reply_mode(text_replies: bool, results: bool) -> &'static str {
    level_name(ReplyLevel::of(text_replies, results))
}

/// One group of the list: its title, the rows shown and how many rows of
/// that kind the scope has without the search.
struct Group<'a> {
    title: &'static str,
    rows: Vec<&'a Row>,
    total: usize,
}

/// What the list shows: grouped rows, or why it is empty.
enum Content<'a> {
    Groups(Vec<Group<'a>>),
    NothingShared,
    NoMatches,
}

fn content<'a>(all: &'a [Row], query: &str, scope: Scope) -> Content<'a> {
    if all.is_empty() {
        return Content::NothingShared;
    }
    let shown = rows::visible(all, query, scope);
    if shown.is_empty() {
        return Content::NoMatches;
    }
    let in_scope = rows::visible(all, "", scope);
    let total = |kind: rows::Kind| in_scope.iter().filter(|r| r.key.kind == kind).count();
    let (chats, projects): (Vec<&Row>, Vec<&Row>) = shown
        .into_iter()
        .partition(|r| r.key.kind == rows::Kind::Chat);
    Content::Groups(
        [
            ("Chats", chats, total(rows::Kind::Chat)),
            ("Projects", projects, total(rows::Kind::Project)),
        ]
        .into_iter()
        .filter(|(_, rows, _)| !rows.is_empty())
        .map(|(title, rows, total)| Group { title, rows, total })
        .collect(),
    )
}

impl Controller {
    pub(in crate::desktop::macos) fn conversations_page(
        &self,
        view: &NSView,
        l: &Layout,
        meta: &Profile,
        status: &str,
    ) {
        let core = self.core();
        let check = core.check.status;
        let ready = check == Status::Ready;
        let loading = core.inventory.is_some() || core.project_catalog.is_some();
        let all = rows::rows(meta, &core.check.titles);
        drop(core);
        let counts = Counts::of(&all);
        let (query, scope) = {
            let mut ui = self.ivars().ui.borrow_mut();
            ui.counts = counts;
            (ui.query.clone(), ui.scope)
        };
        let subtitle = if meta.dispatch_paused {
            tr("Paused from WeChat with 暂停. Nothing is forwarded until you resume here.")
        } else if status == "Online" {
            tr("Choose which chats and projects WeChat can reach.")
        } else {
            tr(status_hint(status, ready, check, counts.all > 0))
        };
        let can_add = ready && !loading;
        let add = Action {
            title: if loading { "Loading…" } else { "Add chat" },
            symbol: Some("plus"),
            kind: if meta.dispatch_paused {
                Kind::Secondary
            } else {
                Kind::Primary
            },
            action: sel!(grant:),
            enabled: can_add,
        };
        let actions = if troubled(status) && !meta.dispatch_paused {
            vec![
                Action {
                    title: "Reconnect",
                    symbol: Some("arrow.clockwise"),
                    kind: Kind::Primary,
                    action: sel!(reconnect:),
                    enabled: true,
                },
                Action {
                    kind: Kind::Secondary,
                    ..add
                },
            ]
        } else if meta.dispatch_paused {
            vec![
                Action {
                    title: "Resume forwarding",
                    symbol: Some("play.fill"),
                    kind: Kind::Primary,
                    action: sel!(resumeForwarding:),
                    enabled: true,
                },
                add,
            ]
        } else {
            vec![
                add,
                Action {
                    title: "Share project",
                    symbol: Some("folder.badge.plus"),
                    kind: Kind::Secondary,
                    action: sel!(grantProject:),
                    enabled: can_add,
                },
            ]
        };
        let buttons = self.header(view, l, tr("Conversations"), subtitle, &actions);
        if can_add && !meta.dispatch_paused && status == "Online" {
            buttons[0].setKeyEquivalent(&ns("\r"));
        }

        let list = l.list;
        let mode = meta
            .binding
            .as_ref()
            .map_or(ChatMode::ReadOnly, |b| b.chat_mode());
        self.default_chat_banner(view, list, meta.phone_english, mode);
        let area = Frame::new(list.x, list.y, list.w, list.h - BANNER - 12.);
        card(view, super::super::frame(area));
        let p = style::current();
        match content(&all, &query, scope) {
            Content::Groups(groups) => {
                let width = area.w - 2.;
                let c = layout::columns(width - 16.);
                let heads: [(&str, f64, bool); 3] = [
                    ("Name", c.text_x, true),
                    ("Reply", c.chip_x, !c.compact),
                    ("WeChat command", c.command_x + 10., true),
                ];
                for (title, x, shown) in heads {
                    if shown {
                        widgets::label(
                            view,
                            tr(title),
                            rect(area.x + x, area.top() - 26., 160., 16.),
                            Type::Caption,
                            p.body,
                        );
                    }
                }
                rule(
                    view,
                    rect(area.x + 1., area.top() - COLUMNS, area.w - 2., 1.),
                );
                let rows_h: f64 = groups
                    .iter()
                    .map(|g| GROUP + ROW * g.rows.len() as f64)
                    .sum::<f64>()
                    + 6.;
                let scroll =
                    Frame::new(area.x + 1., area.y + 4., area.w - 2., area.h - COLUMNS - 5.);
                let (doc, width) = self.scroll_area(view, scroll, rows_h);
                let c = layout::columns(width);
                let mut y = doc.frame().size.height;
                let searching = !query.trim().is_empty();
                for Group { title, rows, total } in &groups {
                    y -= GROUP;
                    let count = if searching {
                        hits(rows.len(), *total, true)
                    } else {
                        total.to_string()
                    };
                    widgets::label(
                        &doc,
                        &format!("{}  {count}", tr(title)),
                        rect(16., y + 7., width - 32., 18.),
                        Type::Heading,
                        p.text,
                    );
                    for (i, row) in rows.iter().enumerate() {
                        y -= ROW;
                        if i > 0 {
                            rule(&doc, rect(c.text_x, y + ROW, width - c.text_x - 16., 1.));
                        }
                        self.grant_row(&doc, row, y, &c, !loading);
                    }
                }
            }
            Content::NothingShared => self.list_message(
                view,
                area,
                "tray",
                tr("No shared chats yet"),
                tr("Add a chat or share a project. Everything else stays private."),
                None,
            ),
            Content::NoMatches => {
                let title = match crate::desktop::macos::localization::english() {
                    true => format!("No matches for “{query}”"),
                    false => format!("没有匹配「{query}」的会话"),
                };
                let title = if query.trim().is_empty() {
                    tr("Nothing of this kind is shared").to_owned()
                } else {
                    title
                };
                self.list_message(
                    view,
                    area,
                    "magnifyingglass",
                    &title,
                    tr("Search looks at titles, folders, projects, aliases and nicknames."),
                    Some(("Show all", sel!(clearSearch:))),
                );
            }
        }
    }

    /// The default read-only chat, apart from the grants.
    /// 默认聊天: the level in force, and the phone words that return to it.
    fn default_chat_banner(&self, view: &NSView, list: Frame, phone_english: bool, mode: ChatMode) {
        let p = style::current();
        let top = list.top();
        let banner = rect(list.x, top - BANNER, list.w, BANNER);
        let (fill, icon, tint) = if mode.tools().is_some() {
            (Fill::Caution, "person.badge.key.fill", p.warning)
        } else {
            (Fill::Tint, "lock.shield.fill", p.accent)
        };
        surface(view, banner, fill, style::SURFACE_RADIUS);
        // Icon, name, level and button share the banner's middle line.
        let middle = top - BANNER / 2.;
        crate::desktop::macos::window::controls::symbol(
            view,
            icon,
            rect(list.x + 18., middle - 10., 20., 20.),
            15.,
            &style::color(tint),
        );
        let name_w = 110.;
        widgets::label(
            view,
            tr("Default chat"),
            widgets::line_centered_on(list.x + 48., middle, name_w, Type::Name),
            Type::Name,
            p.text,
        );
        let back = return_command(phone_english);
        let copy_title = say("Copy Return Command", "复制返回指令");
        let copy_w = button_width(copy_title, true);
        // Clear of the banner's right edge in both languages.
        let copy_x = list.right() - copy_w - 16.;
        let caption_x = list.x + 48. + name_w;
        let caption = if mode == ChatMode::ReadOnly {
            say("Read only · history in WeChat", "只读 · 记录在微信").to_owned()
        } else {
            chat::mode_caption(mode)
        };
        widgets::label(
            view,
            &caption,
            widgets::line_centered_on(
                caption_x,
                middle,
                (copy_x - 12. - caption_x).max(40.),
                Type::Caption,
            ),
            Type::Caption,
            p.body,
        );
        let copy = self.copy_button(
            view,
            back,
            copy_title,
            rect(copy_x, middle - 17., copy_w, 34.),
        );
        copy.setToolTip(Some(&NSString::from_str(&format!(
            "{} {back}",
            say("Copies the phone words:", "拷贝手机指令："),
        ))));
    }

    /// A light button that copies `value`; it reads "Copied" for a moment.
    fn copy_button(
        &self,
        view: &NSView,
        value: &str,
        title: &str,
        frame: objc2_foundation::NSRect,
    ) -> Retained<Button> {
        let button = Button::new(
            self.mtm(),
            Kind::Link,
            title,
            Some("doc.on.doc"),
            frame,
            self.target(),
            sel!(copyCommand:),
        );
        button.setTag(self.copy_tag(value));
        button.setAccessibilityLabel(Some(&NSString::from_str(&format!(
            "{} {value}",
            tr("Copy phone command")
        ))));
        view.addSubview(&button);
        button
    }

    fn grant_row(&self, doc: &NSView, row: &Row, y: f64, c: &layout::Columns, enabled: bool) {
        let p = style::current();
        let open = row.key.kind == rows::Kind::Chat && crate::platform::canonical_uuid(&row.key.id);
        let name_w = if open { c.text_w - 34. } else { c.text_w };
        let icon = match row.key.kind {
            rows::Kind::Chat => "bubble.left",
            rows::Kind::Project => "folder",
        };
        let role = if row.text_replies {
            Role::Accent
        } else {
            Role::Blue
        };
        tile(doc, icon, c.icon_x, y + 14., role);
        widgets::label(
            doc,
            &row.title,
            rect(c.text_x, y + 32., name_w, 20.),
            Type::Name,
            p.text,
        );
        // Temporary access leads, so it is never the part cut off; the label
        // keeps the whole line as its tooltip.
        let mut meta: Vec<String> = Vec::new();
        if row.needs_review {
            meta.push(tr("Needs review").to_owned());
        }
        meta.extend(ends_note(row.expires_ms));
        if c.compact {
            meta.push(reply_mode(row.text_replies, row.results).to_owned());
        }
        meta.push(match row.key.kind {
            rows::Kind::Chat => row.context.clone(),
            rows::Kind::Project => tr("Project, incl. future chats").to_owned(),
        });
        if let Some(project) = &row.project {
            meta.push(format!("{} {project}", tr("In project")));
        }
        if let Some(label) = &row.label {
            meta.push(format!("{} {label}", tr("Nickname")));
        }
        widgets::label(
            doc,
            &meta.join("  ·  "),
            rect(c.text_x, y + 12., c.text_w, 18.),
            Type::Caption,
            p.body,
        );
        let index = {
            let mut ui = self.ivars().ui.borrow_mut();
            ui.grants.push(row.key.clone());
            ui.grants.len() as isize - 1
        };
        if open {
            let button = Button::new(
                self.mtm(),
                Kind::Link,
                "",
                Some("arrow.up.right.square"),
                rect(c.text_x + name_w, y + 28., 30., 28.),
                self.target(),
                sel!(openSharedChat:),
            );
            button.setTag(index);
            let title = ns(&format!("{} · {}", tr("Open in Codex"), row.title));
            button.setToolTip(Some(&title));
            button.setAccessibilityLabel(Some(&title));
            doc.addSubview(&button);
        }
        // WeChat replies: the chip when there is room, a small button by the
        // command when narrow. Same action, same purpose.
        // Spoken and shown with the current level, so it is clear in a
        // compact row too.
        let purpose = format!(
            "{} {} · {}",
            tr("WeChat replies:"),
            reply_mode(row.text_replies, row.results),
            row.title
        );
        let edit = if c.compact {
            Button::new(
                self.mtm(),
                Kind::Link,
                "",
                Some(match ReplyLevel::of(row.text_replies, row.results) {
                    ReplyLevel::Status => "eye.slash",
                    ReplyLevel::Answer => "text.bubble",
                    ReplyLevel::AnswerAndFiles => "doc.badge.arrow.up.fill",
                }),
                rect(c.files_x, y + 14., c.files_w, 36.),
                self.target(),
                sel!(editReplies:),
            )
        } else {
            // "›" says the chip opens a choice.
            let mode = format!("{} ›", reply_mode(row.text_replies, row.results));
            let chip_w = (mode
                .chars()
                .map(|ch| if ch.is_ascii() { 6.6 } else { 12.2 })
                .sum::<f64>()
                + 20.)
                .min(c.chip_w);
            let chip = rect(c.chip_x, y + 20., chip_w, 24.);
            surface(
                doc,
                chip,
                if row.text_replies {
                    Fill::Tint
                } else {
                    Fill::Chip
                },
                7.,
            );
            Button::new(
                self.mtm(),
                Kind::Link,
                &mode,
                None,
                chip,
                self.target(),
                sel!(editReplies:),
            )
        };
        edit.setTag(index);
        edit.setEnabled(enabled && !row.needs_review);
        edit.setToolTip(Some(&NSString::from_str(&purpose)));
        edit.setAccessibilityLabel(Some(&NSString::from_str(&purpose)));
        doc.addSubview(&edit);
        let command = rect(c.command_x, y + 14., c.command_w, 36.);
        if row.needs_review {
            // The phone cannot use it yet, so the row offers the review
            // instead of a command that would not work.
            let review = Button::new(
                self.mtm(),
                Kind::Link,
                tr("Review…"),
                Some("checkmark.shield"),
                command,
                self.target(),
                sel!(reviewGrant:),
            );
            review.setTag(index);
            review.setEnabled(enabled);
            let purpose = format!(
                "{} {}",
                tr("Check this chat again before using it:"),
                row.title
            );
            review.setToolTip(Some(&NSString::from_str(&purpose)));
            review.setAccessibilityLabel(Some(&NSString::from_str(&purpose)));
            doc.addSubview(&review);
        } else {
            let copy = self.copy_button(doc, &row.command, &row.command, command);
            copy.setToolTip(Some(&NSString::from_str(&format!(
                "{} {}",
                tr("Copy it, then send it in WeChat to switch there. Nothing changes on this Mac:"),
                row.command
            ))));
        }
        let revoke = Button::new(
            self.mtm(),
            Kind::Remove,
            "",
            Some("minus.circle"),
            rect(c.action_x, y + 14., c.action_w, 36.),
            self.target(),
            sel!(removeGrant:),
        );
        revoke.setTag(index);
        revoke.setEnabled(enabled);
        let purpose = format!("{} {}…", tr("Revoke access for"), row.title);
        revoke.setToolTip(Some(&NSString::from_str(&purpose)));
        revoke.setAccessibilityLabel(Some(&NSString::from_str(&purpose)));
        doc.addSubview(&revoke);
    }

    pub(in crate::desktop::macos) fn open_shared_chat(&self, tag: isize) {
        let key = rows::key_at(&self.ivars().ui.borrow().grants, tag).cloned();
        let opened = key
            .as_ref()
            .and_then(|key| rows::codex_url(&self.meta(), key))
            .and_then(|url| NSURL::URLWithString(&NSString::from_str(&url)))
            .is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url));
        if !opened {
            self.inform(
                crate::desktop::macos::sheet::Tone::Info,
                tr("Could not open the chat"),
                tr("Search for the chat by name in Codex."),
                "",
            );
        }
    }

    /// An empty or no-results message centered in the list, with an
    /// optional recovery action.
    fn list_message(
        &self,
        view: &NSView,
        area: Frame,
        icon: &str,
        title: &str,
        body: &str,
        action: Option<(&'static str, objc2::runtime::Sel)>,
    ) {
        let p = style::current();
        let mid = area.y + area.h / 2.;
        let w = (area.w - 60.).min(420.);
        let x = area.x + (area.w - w) / 2.;
        tile(
            view,
            icon,
            area.x + area.w / 2. - 18.,
            mid + 34.,
            Role::Body,
        );
        let heading = widgets::label(view, title, rect(x, mid + 4., w, 22.), Type::Name, p.text);
        heading.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        let text = widgets::wrapping(
            view,
            body,
            rect(x, mid - 40., w, 40.),
            Type::Body,
            p.body,
            2,
        );
        text.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        if let Some((label, selector)) = action {
            let bw = super::super::controls::button_width(label, true);
            self.styled_button(
                view,
                Kind::Link,
                label,
                Some("xmark.circle"),
                selector,
                rect(area.x + (area.w - bw) / 2., mid - 84., bw, 34.),
                true,
            );
        }
    }
}

/// What to send on the phone to return to the default chat.
pub(in crate::desktop::macos) fn return_command(phone_english: bool) -> &'static str {
    if phone_english {
        "back to default chat"
    } else {
        "返回默认聊天"
    }
}
