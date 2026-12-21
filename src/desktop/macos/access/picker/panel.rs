//! The picker panel: a search field over a scrolling result list, then the
//! grant options with their labels, a safety note and Review. The list is a
//! view-based table, so only the rows on screen exist as views, however long
//! the inventory. Typing filters in memory; nothing is asked of Codex again.
//!
//! Review needs an entry the user picked under the current search. The
//! caller checks the options and shows its review sheet over the picker;
//! Back from that sheet returns here with the search, scroll position,
//! choice and every option as they were.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor,
    NSControl, NSControlTextEditingDelegate, NSImage, NSImageView, NSPanel, NSPopUpButton,
    NSScrollView, NSSearchField, NSSearchFieldDelegate, NSSegmentedControl, NSTableColumn,
    NSTableColumnResizingOptions, NSTableView, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewSelectionHighlightStyle, NSTableViewStyle, NSTextField, NSTextFieldDelegate,
    NSTextView, NSUserInterfaceItemIdentification, NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSIndexSet, NSNotification, NSSize, NSString};

use super::form::{
    default_duration, duration_title, Draft, DEFAULT_REPLY, DURATIONS, REPLY_LEVELS,
};
use super::model::{Choice, Model};
use crate::desktop::macos::access::replies::{level_name, level_note};
use crate::desktop::macos::localization::say;
use crate::desktop::macos::placement;
use crate::desktop::macos::sheet::run_modal;
use crate::desktop::macos::window::form_grid::{self, Field};
use crate::desktop::macos::window::layout::Frame;
use crate::desktop::macos::window::style::{self, Type};
use crate::desktop::macos::window::widgets::{
    inputs, label, surface, wrapping, Button, Fill, Kind, Surface,
};
use crate::desktop::macos::{localization, ns, tr, window::rect, Controller};

const WIDTH: f64 = 620.;
const HEIGHT: f64 = 690.;
const MARGIN: f64 = 24.;
const ROW: f64 = 50.;
/// From the top of the panel to the top of the result list.
const LIST_GAP: f64 = 164.;
/// The most the result list gives up on a short screen; two rows stay.
const MAX_SHRINK: f64 = 136.;
/// The action buttons along the bottom.
const BUTTON_H: f64 = 32.;
const BOTTOM: f64 = 18.;
const REVIEW: isize = 1;
const CELL: &str = "choice";

/// What one picker shows.
pub(in crate::desktop::macos) struct Request<'a> {
    pub title: &'a str,
    pub intro: String,
    pub search: &'a str,
    pub note: &'a str,
    pub choices: Vec<Choice>,
}

struct Parts {
    search: Retained<NSSearchField>,
    table: Retained<NSTableView>,
    empty: Retained<NSTextField>,
    count: Retained<NSTextField>,
    nickname: Retained<NSTextField>,
    alias: Retained<NSTextField>,
    duration: Retained<NSPopUpButton>,
    reply: Retained<NSSegmentedControl>,
    note: Retained<NSTextField>,
    scope: String,
    error: Retained<NSTextField>,
    review: Retained<Button>,
    cancel: Retained<Button>,
}

pub(in crate::desktop::macos) struct Ivars {
    model: RefCell<Model>,
    parts: OnceCell<Parts>,
    /// Set while the table is changed from code, so its notifications are
    /// not mistaken for a click.
    syncing: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTPicker"]
    #[ivars = Ivars]
    pub(in crate::desktop::macos) struct Picker;

    unsafe impl NSObjectProtocol for Picker {}

    unsafe impl NSControlTextEditingDelegate for Picker {
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, _note: &NSNotification) {
            self.filter();
        }

        /// Arrow keys move through the results while the caret stays in the
        /// search field; Esc clears a search before it cancels.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn do_command(&self, _control: &NSControl, _view: &NSTextView, command: Sel) -> bool {
            if command == sel!(moveDown:) || command == sel!(moveUp:) {
                self.step(command == sel!(moveDown:));
                true
            } else if command == sel!(cancelOperation:) {
                if self.parts().search.stringValue().length() == 0 {
                    stop(self.mtm(), 0);
                } else {
                    self.parts().search.setStringValue(&NSString::from_str(""));
                    self.filter();
                }
                true
            } else if command == sel!(insertNewline:) {
                self.review();
                true
            } else {
                false
            }
        }
    }

    unsafe impl NSTextFieldDelegate for Picker {}

    unsafe impl NSSearchFieldDelegate for Picker {}

    unsafe impl NSTableViewDataSource for Picker {
        #[unsafe(method(numberOfRowsInTableView:))]
        fn number_of_rows(&self, _table: &NSTableView) -> isize {
            self.ivars().model.borrow().shown() as isize
        }
    }

    unsafe impl NSTableViewDelegate for Picker {
        #[unsafe(method_id(tableView:viewForTableColumn:row:))]
        fn view_for_row(
            &self,
            table: &NSTableView,
            _column: Option<&NSTableColumn>,
            row: isize,
        ) -> Option<Retained<NSView>> {
            usize::try_from(row).ok().and_then(|row| self.cell(table, row))
        }

        #[unsafe(method(tableViewSelectionDidChange:))]
        fn selection_did_change(&self, _note: &NSNotification) {
            if self.ivars().syncing.get() {
                return;
            }
            let row = usize::try_from(self.parts().table.selectedRow()).ok();
            self.ivars().model.borrow_mut().choose_row(row);
            self.paint_rows();
            self.update();
        }
    }

    impl Picker {
        #[unsafe(method(review:))]
        fn review_action(&self, _sender: Option<&NSObject>) {
            self.review();
        }

        #[unsafe(method(cancel:))]
        fn cancel_action(&self, _sender: Option<&NSObject>) {
            stop(self.mtm(), 0);
        }

        #[unsafe(method(replyChanged:))]
        fn reply_changed(&self, _sender: Option<&NSObject>) {
            self.explain_reply();
        }
    }
);

fn stop(mtm: MainThreadMarker, code: isize) {
    NSApplication::sharedApplication(mtm).stopModalWithCode(code);
}

impl Picker {
    fn new(mtm: MainThreadMarker, choices: Vec<Choice>) -> Retained<Picker> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            model: RefCell::new(Model::new(choices)),
            parts: OnceCell::new(),
            syncing: Cell::new(false),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn parts(&self) -> &Parts {
        self.ivars()
            .parts
            .get()
            .expect("picker parts are built first")
    }

    /// Builds the panel's content into `root`.
    /// `shrink` takes height from the result list only, for short screens.
    fn build(&self, root: &NSView, request: &Request, shrink: f64) {
        let mtm = self.mtm();
        let p = style::current();
        let inner = WIDTH - MARGIN * 2.;
        let top = HEIGHT - shrink;
        let list_y = Lower::new().list_bottom;
        // The list fills what the search above and the options below leave.
        let list_h = top - LIST_GAP - list_y;
        label(
            root,
            tr(request.title),
            rect(MARGIN, top - 64., inner, 30.),
            Type::Title,
            p.text,
        );
        wrapping(
            root,
            &request.intro,
            rect(MARGIN, top - 110., inner, 40.),
            Type::Body,
            p.body,
            2,
        );

        let search = inputs::search(
            mtm,
            rect(MARGIN, top - 150., inner, form_grid::CONTROL_H),
            tr(request.search),
        );
        unsafe { search.setDelegate(Some(ProtocolObject::from_ref(self))) };
        root.addSubview(&search);

        let card = surface(
            root,
            rect(MARGIN, list_y, inner, list_h),
            Fill::Surface,
            style::SURFACE_RADIUS,
        );
        let table = self.table(rect(0., 0., inner - 2., list_h - 2.));
        let scroll =
            NSScrollView::initWithFrame(mtm.alloc(), rect(1., 1., inner - 2., list_h - 2.));
        scroll.setDocumentView(Some(&table));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        card.addSubview(&scroll);
        let empty = wrapping(
            &card,
            tr("No matches. Try fewer words, or clear the search."),
            rect(24., (list_h - 36.) / 2., inner - 48., 36.),
            Type::Body,
            p.body,
            2,
        );
        empty.setAlignment(objc2_app_kit::NSTextAlignment::Center);
        // The options below the list, top to bottom on one grid: the count,
        // nickname and alias, duration and replies with what the choice
        // means, the safety note, any error, then the actions.
        let layout = Lower::new();
        let count = label(root, "", frame(layout.count), Type::Caption, p.body);
        let [nick_col, alias_col] = [layout.names.0, layout.names.1];
        caption(root, "Nickname on the phone (optional)", nick_col.caption);
        caption(root, "WeChat alias", alias_col.caption);
        let nickname = field(
            root,
            frame(form_grid::text_field(nick_col.control)),
            "e.g. Design",
            "Nickname on the phone (optional)",
        );
        let alias = field(
            root,
            frame(form_grid::text_field(alias_col.control)),
            "Automatic",
            "WeChat alias",
        );

        let [lasts, replies] = [layout.terms.0, layout.terms.1];
        caption(root, "Access lasts", lasts.caption);
        label(
            root,
            say("WeChat replies", "微信回复"),
            frame(replies.caption),
            Type::Caption,
            p.body,
        );
        let durations: Vec<String> = DURATIONS
            .iter()
            .map(|e| tr(duration_title(*e)).to_owned())
            .collect();
        let duration = inputs::dropdown(
            mtm,
            frame(lasts.control),
            &durations,
            default_duration(),
            tr("Access lasts"),
        );
        root.addSubview(&duration);
        let titles: Vec<&str> = REPLY_LEVELS.iter().map(|l| level_name(*l)).collect();
        let reply = inputs::segments(mtm, &titles, say("WeChat replies", "微信回复"));
        reply.setFrame(frame(replies.control));
        reply.setSelectedSegment(DEFAULT_REPLY as isize);
        unsafe {
            reply.setTarget(Some(self));
            reply.setAction(Some(sel!(replyChanged:)));
        }
        root.addSubview(&reply);

        // One note under both: what the access keeps, then what the reply
        // choice means. It follows the choice.
        let note = wrapping(root, "", frame(layout.note), Type::Caption, p.body, 2);
        let error = wrapping(root, "", frame(layout.error), Type::Caption, p.danger, 2);

        let target: &NSObject = self;
        let review_w = 120.;
        let review = Button::new(
            mtm,
            Kind::Primary,
            tr("Review…"),
            None,
            rect(WIDTH - MARGIN - review_w, BOTTOM, review_w, BUTTON_H),
            target,
            sel!(review:),
        );
        review.setKeyEquivalent(&NSString::from_str("\r"));
        let cancel = Button::new(
            mtm,
            Kind::Secondary,
            tr("Cancel"),
            None,
            rect(
                WIDTH - MARGIN - review_w - 12. - 100.,
                BOTTOM,
                100.,
                BUTTON_H,
            ),
            target,
            sel!(cancel:),
        );
        root.addSubview(&review);
        root.addSubview(&cancel);
        let parts = Parts {
            search,
            table,
            empty,
            count,
            nickname,
            alias,
            duration,
            reply,
            note,
            scope: tr(request.note).to_owned(),
            error,
            review,
            cancel,
        };
        // Tab and Shift-Tab in reading order: search, results, names,
        // terms, then the actions.
        inputs::key_loop(&[
            &parts.search,
            &parts.table,
            &parts.nickname,
            &parts.alias,
            &parts.duration,
            &parts.reply,
            &parts.cancel,
            &parts.review,
        ]);
        if self.ivars().parts.set(parts).is_err() {
            unreachable!("a picker is built once");
        }
        self.explain_reply();
    }

    /// The note says what the access keeps and what the reply choice means.
    fn explain_reply(&self) {
        let parts = self.parts();
        let level = usize::try_from(parts.reply.selectedSegment())
            .ok()
            .and_then(|i| REPLY_LEVELS.get(i));
        let note = match level {
            Some(l) => format!("{} {}", parts.scope, level_note(*l)),
            None => parts.scope.clone(),
        };
        parts.note.setStringValue(&NSString::from_str(&note));
    }

    fn table(&self, frame: objc2_foundation::NSRect) -> Retained<NSTableView> {
        let mtm = self.mtm();
        let table = NSTableView::initWithFrame(mtm.alloc(), frame);
        let column = NSTableColumn::initWithIdentifier(mtm.alloc(), &NSString::from_str(CELL));
        column.setWidth(frame.size.width);
        column.setResizingMask(NSTableColumnResizingOptions::AutoresizingMask);
        table.addTableColumn(&column);
        table.setHeaderView(None);
        table.setStyle(NSTableViewStyle::Plain);
        table.setRowHeight(ROW);
        table.setIntercellSpacing(NSSize::new(0., 0.));
        table.setBackgroundColor(&NSColor::clearColor());
        // Rows draw their own pale selection, so dark text stays readable.
        table.setSelectionHighlightStyle(NSTableViewSelectionHighlightStyle::None);
        table.setAccessibilityLabel(Some(&ns("Results")));
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(self)));
            table.setDelegate(Some(ProtocolObject::from_ref(self)));
            table.setTarget(Some(self));
            table.setDoubleAction(Some(sel!(review:)));
        }
        table
    }

    /// A row view, reused from the table when one is free.
    fn cell(&self, table: &NSTableView, row: usize) -> Option<Retained<NSView>> {
        let model = self.ivars().model.borrow();
        let choice = model.at(row)?;
        let id = NSString::from_str(CELL);
        let reused = unsafe { table.makeViewWithIdentifier_owner(&id, None) }
            .and_then(|v| v.downcast::<Surface>().ok());
        let cell = reused.unwrap_or_else(|| self.new_cell(table, &id));
        let fields = cell.subviews();
        for (i, text) in [&choice.title, &choice.context].into_iter().enumerate() {
            if let Some(field) = fields
                .iter()
                .nth(i)
                .and_then(|v| v.downcast::<NSTextField>().ok())
            {
                let value = NSString::from_str(text);
                field.setStringValue(&value);
                field.setToolTip(Some(&value));
            }
        }
        mark(&cell, model.chosen_row() == Some(row));
        Some(Retained::into_super(cell))
    }

    fn new_cell(&self, table: &NSTableView, id: &NSString) -> Retained<Surface> {
        let p = style::current();
        let w = table.bounds().size.width;
        let cell = Surface::new(
            self.mtm(),
            rect(0., 0., w, ROW),
            Fill::Plain,
            style::CONTROL_RADIUS,
        );
        cell.setIdentifier(Some(id));
        let grow = NSAutoresizingMaskOptions::ViewWidthSizable;
        label(&cell, "", rect(14., 25., w - 56., 18.), Type::Name, p.text)
            .setAutoresizingMask(grow);
        label(
            &cell,
            "",
            rect(14., 7., w - 56., 16.),
            Type::Caption,
            p.body,
        )
        .setAutoresizingMask(grow);
        // The chosen row has a checkmark as well as the pale fill.
        let check = NSImageView::initWithFrame(self.mtm().alloc(), rect(w - 36., 15., 20., 20.));
        let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("checkmark.circle.fill"),
            Some(&ns("Chosen")),
        );
        check.setImage(image.as_deref());
        check.setContentTintColor(Some(&style::color(p.accent)));
        check.setAutoresizingMask(NSAutoresizingMaskOptions::ViewMinXMargin);
        check.setHidden(true);
        cell.addSubview(&check);
        cell
    }

    /// Repaints the rows on screen after the choice changed.
    fn paint_rows(&self) {
        let table = &self.parts().table;
        let chosen = self.ivars().model.borrow().chosen_row();
        let range = table.rowsInRect(table.visibleRect());
        for row in range.location..range.location + range.length {
            let view = table.viewAtColumn_row_makeIfNecessary(0, row as isize, false);
            if let Some(cell) = view.and_then(|v| v.downcast::<Surface>().ok()) {
                mark(&cell, chosen == Some(row));
            }
        }
    }

    /// Re-filters for the typed search and shows the choice if it survived.
    fn filter(&self) {
        let typed = self.parts().search.stringValue().to_string();
        self.ivars().model.borrow_mut().filter(&typed);
        let chosen = self.ivars().model.borrow().chosen_row();
        self.sync(|table| {
            table.reloadData();
            match chosen {
                Some(row) => select(table, row),
                None => unsafe { table.deselectAll(None) },
            }
            if table.numberOfRows() > 0 {
                table.scrollRowToVisible(chosen.unwrap_or(0) as isize);
            }
        });
        self.update();
    }

    fn step(&self, down: bool) {
        let row = self.ivars().model.borrow_mut().step(down);
        if let Some(row) = row {
            self.sync(|table| {
                select(table, row);
                table.scrollRowToVisible(row as isize);
            });
            self.paint_rows();
        }
        self.update();
    }

    fn sync(&self, change: impl FnOnce(&NSTableView)) {
        self.ivars().syncing.set(true);
        change(&self.parts().table);
        self.ivars().syncing.set(false);
    }

    /// Count, empty state, alias hint, Review and Esc after any change.
    fn update(&self) {
        let parts = self.parts();
        let model = self.ivars().model.borrow();
        let typed = parts.search.stringValue().to_string();
        parts
            .count
            .setStringValue(&NSString::from_str(&localization::hits(
                model.shown(),
                model.total(),
                !typed.trim().is_empty(),
            )));
        parts.empty.setHidden(model.shown() > 0);
        parts.review.setEnabled(model.chosen_for(&typed).is_some());
        let hint = match model.chosen() {
            Some(choice) => format!("{} {}", tr("Automatic:"), choice.alias),
            None => tr("Automatic").to_owned(),
        };
        parts
            .alias
            .setPlaceholderString(Some(&NSString::from_str(&hint)));
        // Esc clears a search first; only an empty search lets it cancel.
        let esc = if typed.is_empty() { "\u{1b}" } else { "" };
        parts.cancel.setKeyEquivalent(&NSString::from_str(esc));
        parts.error.setStringValue(&NSString::from_str(""));
    }

    fn review(&self) {
        let typed = self.parts().search.stringValue().to_string();
        if self.ivars().model.borrow().chosen_for(&typed).is_some() {
            stop(self.mtm(), REVIEW);
        } else {
            self.show_error("Choose one entry from the list.");
        }
    }

    /// The table and search only hold weak references to the picker; clear
    /// them before it goes away.
    fn detach(&self) {
        let parts = self.parts();
        unsafe {
            parts.table.setDataSource(None);
            parts.table.setDelegate(None);
            parts.table.setTarget(None);
            parts.search.setDelegate(None);
        }
    }

    fn show_error(&self, why: &str) {
        self.parts().error.setStringValue(&ns(why));
    }

    fn draft(&self) -> Draft {
        let parts = self.parts();
        Draft {
            alias: parts.alias.stringValue().to_string(),
            nickname: parts.nickname.stringValue().to_string(),
            duration: usize::try_from(parts.duration.indexOfSelectedItem()).ok(),
            reply: usize::try_from(parts.reply.selectedSegment()).ok(),
        }
    }

    /// The deliberate choice under the search as typed now.
    fn current(&self) -> Option<usize> {
        let typed = self.parts().search.stringValue().to_string();
        self.ivars().model.borrow().chosen_for(&typed)
    }
}

/// Shows whether a row is the choice: a pale fill and a checkmark.
fn mark(cell: &Surface, chosen: bool) {
    cell.set_fill(if chosen { Fill::Tint } else { Fill::Plain });
    if let Some(check) = cell.subviews().iter().nth(2) {
        check.setHidden(!chosen);
    }
}

fn select(table: &NSTableView, row: usize) {
    table.selectRowIndexes_byExtendingSelection(&NSIndexSet::indexSetWithIndex(row), false);
}

/// An editable field, spoken as the caption above it even when filled.
fn field(
    view: &NSView,
    frame: objc2_foundation::NSRect,
    placeholder: &str,
    name: &str,
) -> Retained<NSTextField> {
    let field = inputs::text(view.mtm(), false, "", tr(placeholder), tr(name));
    field.setFrame(frame);
    view.addSubview(&field);
    field
}

fn frame(f: Frame) -> objc2_foundation::NSRect {
    rect(f.x, f.y, f.w, f.h)
}

/// A caption over a field, in the user's language.
fn caption(view: &NSView, text: &str, at: Frame) {
    let p = style::current();
    label(view, tr(text), frame(at), Type::Caption, p.body);
}

/// Where the options under the result list go, on the shared form grid.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lower {
    list_bottom: f64,
    count: Frame,
    names: (Field, Field),
    terms: (Field, Field),
    note: Frame,
    error: Frame,
}

impl Lower {
    fn new() -> Lower {
        let inner = WIDTH - MARGIN * 2.;
        let [left, right] = form_grid::columns(MARGIN, inner, 2)[..] else {
            unreachable!("two columns")
        };
        let field_h = form_grid::CAPTION_H + form_grid::CAPTION_GAP + form_grid::CONTROL_H;
        // From the actions upward: an error (two lines, empty until there
        // is one), the note, then the two rows of fields and the count.
        let error = Frame::new(MARGIN, BOTTOM + BUTTON_H + 6., inner, form_grid::NOTE_H);
        let note = Frame::new(MARGIN, error.y + error.h + 2., inner, form_grid::NOTE_H);
        let terms_top = note.y + note.h + 10. + field_h;
        let terms = (
            form_grid::field(left, terms_top),
            form_grid::field(right, terms_top),
        );
        let names_top = terms_top + form_grid::ROW_GAP + field_h;
        let names = (
            form_grid::field(left, names_top),
            form_grid::field(right, names_top),
        );
        let count = Frame::new(MARGIN, names_top + 10., inner, form_grid::CAPTION_H);
        Lower {
            list_bottom: count.y + count.h + 8.,
            count,
            names,
            terms,
            note,
            error,
        }
    }
}

/// What the review of a picked entry decided.
pub(in crate::desktop::macos) enum Reviewed<T> {
    /// Confirmed: the picker closes with this value.
    Accept(T),
    /// Back to the picker, everything as it was.
    Back,
    /// The options cannot be used; the reason shows in the picker.
    Refuse(&'static str),
}

impl Controller {
    /// Shows a picker until the user cancels or `review` accepts the chosen
    /// entry and the filled-in options. `review` shows its sheet over the
    /// picker; a refusal or Back keeps the search, choice and options.
    pub(in crate::desktop::macos) fn pick<T>(
        &self,
        mut request: Request,
        mut review: impl FnMut(usize, &Draft) -> Reviewed<T>,
    ) -> Option<(usize, T)> {
        let mtm = self.mtm();
        let app = NSApplication::sharedApplication(mtm);
        style::set_current(style::palette_for(&app.effectiveAppearance()));
        // Opens over the window it was chosen from; on a short display only
        // the result list gets shorter.
        let owner = placement::owner(mtm, None);
        let room = placement::visible_area(mtm, owner.as_deref()).map_or(HEIGHT, |f| f.h);
        let shrink = (HEIGHT + 40. - room).clamp(0., MAX_SHRINK);
        let height = HEIGHT - shrink;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            mtm.alloc(),
            rect(0., 0., WIDTH, height),
            NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView,
            NSBackingStoreType::Buffered,
            false,
        );
        unsafe { panel.setReleasedWhenClosed(false) };
        // Modal: it stays visible while the app is in the background, so a
        // result that arrives then never waits on a hidden window.
        panel.setHidesOnDeactivate(false);
        panel.setTitlebarAppearsTransparent(true);
        panel.setTitle(&ns(request.title));
        panel.setTitleVisibility(objc2_app_kit::NSWindowTitleVisibility::Hidden);
        let root = Surface::new(mtm, rect(0., 0., WIDTH, height), Fill::Canvas, 0.);
        panel.setContentView(Some(&root));
        let picker = Picker::new(mtm, std::mem::take(&mut request.choices));
        picker.build(&root, &request, shrink);
        picker.filter();
        placement::center(&panel, owner.as_deref());
        // The caret starts in the search, without a click.
        let search = &picker.parts().search;
        panel.setInitialFirstResponder(Some(search));
        panel.makeFirstResponder(Some(search));

        self.ivars().in_modal.set(true);
        let mut accepted = None;
        while run_modal(&app, &panel) == REVIEW {
            let Some(index) = picker.current() else {
                picker.show_error("Choose one entry from the list.");
                continue;
            };
            match review(index, &picker.draft()) {
                Reviewed::Accept(value) => {
                    accepted = Some((index, value));
                    break;
                }
                Reviewed::Back => panel.makeKeyAndOrderFront(None),
                Reviewed::Refuse(why) => picker.show_error(why),
            }
        }
        panel.orderOut(None);
        picker.detach();
        self.ivars().in_modal.set(false);
        accepted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn above(upper: Frame, lower: Frame) -> bool {
        upper.y >= lower.y + lower.h
    }

    #[test]
    fn the_options_stack_without_overlap_on_one_grid() {
        let l = Lower::new();
        let (nick, alias) = l.names;
        let (lasts, replies) = l.terms;
        // Same left edges as the captions, equal widths, same centre line.
        for f in [nick, alias, lasts, replies] {
            assert_eq!(f.caption.x, f.control.x);
            assert_eq!(f.control.h, form_grid::CONTROL_H);
        }
        assert_eq!(nick.control.w, alias.control.w);
        assert_eq!(
            lasts.control,
            Frame {
                x: nick.control.x,
                ..lasts.control
            }
        );
        assert_eq!(lasts.control.w, replies.control.w);
        assert_eq!(lasts.control.y, replies.control.y);
        assert_eq!(nick.control.x, MARGIN);
        assert_eq!(alias.control.x + alias.control.w, WIDTH - MARGIN);
        // Top to bottom: count, names, terms, the reply's note, the safety
        // note, the error, then the actions.
        assert!(l.list_bottom >= l.count.y + l.count.h);
        assert!(above(l.count, nick.caption));
        assert!(above(nick.control, lasts.caption));
        assert!(above(replies.control, l.note));
        assert_eq!(l.note.x, MARGIN);
        assert!(above(l.note, l.error));
        assert!(l.error.y >= BOTTOM + BUTTON_H);
    }

    #[test]
    fn a_short_screen_keeps_two_result_rows() {
        let list_h = HEIGHT - MAX_SHRINK - LIST_GAP - Lower::new().list_bottom;
        assert!(list_h >= 2. * ROW, "{list_h}");
    }
}
