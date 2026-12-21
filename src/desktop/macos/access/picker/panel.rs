//! The picker panel: a search field over a scrolling result list, then the
//! grant options with their labels, a safety note and Review. The list is a
//! view-based table, so only the rows on screen exist as views, however long
//! the inventory. Typing filters in memory; nothing is asked of Codex again.
//!
//! Review needs an entry the user picked under the current search; the
//! caller still checks the options and shows the system confirmation.

use std::cell::{Cell, OnceCell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor,
    NSControl, NSControlSize, NSControlTextEditingDelegate, NSImage, NSImageView, NSPanel,
    NSPopUpButton, NSScreen, NSScrollView, NSSearchField, NSSearchFieldDelegate,
    NSSegmentDistribution, NSSegmentSwitchTracking, NSSegmentedControl, NSTableColumn,
    NSTableColumnResizingOptions, NSTableView, NSTableViewDataSource, NSTableViewDelegate,
    NSTableViewSelectionHighlightStyle, NSTableViewStyle, NSTextField, NSTextFieldDelegate,
    NSTextView, NSUserInterfaceItemIdentification, NSView, NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSIndexSet, NSNotification, NSSize, NSString};

use super::form::{default_duration, duration_title, Draft, DURATIONS, REPLY_TITLES};
use super::model::{Choice, Model};
use crate::desktop::macos::window::style::{self, Type};
use crate::desktop::macos::window::widgets::{
    label, surface, wrapping, Button, Fill, Kind, Surface,
};
use crate::desktop::macos::{localization, ns, tr, window::rect, Controller};

const WIDTH: f64 = 620.;
const HEIGHT: f64 = 680.;
const MARGIN: f64 = 24.;
const ROW: f64 = 50.;
/// The most the result list gives up on a short screen; about two rows stay.
const MAX_SHRINK: f64 = 144.;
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
    }
);

fn stop(mtm: MainThreadMarker, code: isize) {
    NSApplication::sharedApplication(mtm).stopModalWithCode(code);
}

fn count_text(shown: usize, total: usize) -> String {
    match (shown, localization::english()) {
        // The list itself explains an empty result.
        (0, true) => format!("0 of {total}"),
        (0, false) => format!("0 / {total} 项"),
        (n, true) if n == total => format!("{total} available"),
        (n, false) if n == total => format!("共 {total} 项"),
        (n, true) => format!("Showing {n} of {total}"),
        (n, false) => format!("显示 {n} / {total} 项"),
    }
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
        let half = (inner - 16.) / 2.;
        let top = HEIGHT - shrink;
        let list_h = 254. - shrink;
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

        let search =
            NSSearchField::initWithFrame(mtm.alloc(), rect(MARGIN, top - 152., inner, 30.));
        search.setControlSize(NSControlSize::Large);
        let hint = ns(request.search);
        search.setPlaceholderString(Some(&hint));
        search.setAccessibilityLabel(Some(&hint));
        search.setSendsWholeSearchString(false);
        unsafe { search.setDelegate(Some(ProtocolObject::from_ref(self))) };
        root.addSubview(&search);

        let card = surface(
            root,
            rect(MARGIN, 262., inner, list_h),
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
        let count = label(
            root,
            "",
            rect(MARGIN, 238., inner, 16.),
            Type::Caption,
            p.body,
        );

        label(
            root,
            tr("Nickname on the phone (optional)"),
            rect(MARGIN, 210., half, 16.),
            Type::Caption,
            p.body,
        );
        label(
            root,
            tr("WeChat alias"),
            rect(MARGIN + half + 16., 210., half, 16.),
            Type::Caption,
            p.body,
        );
        let nickname = field(root, rect(MARGIN, 180., half, 26.), "e.g. 支付");
        let alias = field(
            root,
            rect(MARGIN + half + 16., 180., half, 26.),
            "Automatic",
        );

        label(
            root,
            tr("Access lasts"),
            rect(MARGIN, 152., half, 16.),
            Type::Caption,
            p.body,
        );
        label(
            root,
            tr("WeChat receives"),
            rect(MARGIN + half + 16., 152., half, 16.),
            Type::Caption,
            p.body,
        );
        let duration = NSPopUpButton::initWithFrame_pullsDown(
            mtm.alloc(),
            rect(MARGIN - 3., 120., half + 6., 28.),
            false,
        );
        for expiry in DURATIONS {
            duration.addItemWithTitle(&ns(duration_title(expiry)));
        }
        duration.selectItemAtIndex(default_duration() as isize);
        duration.setAccessibilityLabel(Some(&ns("Access lasts")));
        root.addSubview(&duration);
        let titles: Vec<Retained<NSString>> = REPLY_TITLES.iter().map(|t| ns(t)).collect();
        let reply = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &NSArray::from_retained_slice(&titles),
                NSSegmentSwitchTracking::SelectOne,
                None,
                None,
                mtm,
            )
        };
        reply.setFrame(rect(MARGIN + half + 16., 121., half, 26.));
        reply.setSegmentDistribution(NSSegmentDistribution::FillEqually);
        reply.setSelectedSegment(0);
        reply.setAccessibilityLabel(Some(&ns("WeChat receives")));
        root.addSubview(&reply);

        wrapping(
            root,
            tr(request.note),
            rect(MARGIN, 68., inner, 48.),
            Type::Caption,
            p.body,
            3,
        );
        let error = label(
            root,
            "",
            rect(MARGIN, 50., inner, 16.),
            Type::Caption,
            p.danger,
        );

        let target: &NSObject = self;
        let review_w = 120.;
        let review = Button::new(
            mtm,
            Kind::Primary,
            tr("Review…"),
            None,
            rect(WIDTH - MARGIN - review_w, 10., review_w, 34.),
            target,
            sel!(review:),
        );
        review.setKeyEquivalent(&NSString::from_str("\r"));
        let cancel = Button::new(
            mtm,
            Kind::Secondary,
            tr("Cancel"),
            None,
            rect(WIDTH - MARGIN - review_w - 12. - 100., 10., 100., 34.),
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
            error,
            review,
            cancel,
        };
        if self.ivars().parts.set(parts).is_err() {
            unreachable!("a picker is built once");
        }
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
        parts.count.setStringValue(&NSString::from_str(&count_text(
            model.shown(),
            model.total(),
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

/// An editable field; the label above it names it even when it is filled.
fn field(
    view: &NSView,
    frame: objc2_foundation::NSRect,
    placeholder: &str,
) -> Retained<NSTextField> {
    let field = NSTextField::new(view.mtm());
    field.setFrame(frame);
    field.setControlSize(NSControlSize::Large);
    field.setPlaceholderString(Some(&ns(placeholder)));
    view.addSubview(&field);
    field
}

impl Controller {
    /// Shows a picker until the user cancels or `accept` takes the chosen
    /// entry and the filled-in options. `accept` explains a refusal inline,
    /// and the user can correct it without losing the search.
    pub(in crate::desktop::macos) fn pick<T>(
        &self,
        mut request: Request,
        accept: impl Fn(usize, &Draft) -> Result<T, &'static str>,
    ) -> Option<(usize, T)> {
        let mtm = self.mtm();
        let app = NSApplication::sharedApplication(mtm);
        style::set_current(style::palette_for(&app.effectiveAppearance()));
        // On a short screen only the result list gets shorter.
        let room = NSScreen::mainScreen(mtm).map_or(HEIGHT, |s| s.visibleFrame().size.height);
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
        panel.setTitlebarAppearsTransparent(true);
        panel.setTitle(&ns(request.title));
        panel.setTitleVisibility(objc2_app_kit::NSWindowTitleVisibility::Hidden);
        let root = Surface::new(mtm, rect(0., 0., WIDTH, height), Fill::Canvas, 0.);
        panel.setContentView(Some(&root));
        let picker = Picker::new(mtm, std::mem::take(&mut request.choices));
        picker.build(&root, &request, shrink);
        picker.filter();
        panel.center();
        // The caret starts in the search, without a click.
        let search = &picker.parts().search;
        panel.setInitialFirstResponder(Some(search));
        panel.makeFirstResponder(Some(search));

        self.ivars().in_modal.set(true);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        let mut accepted = None;
        while app.runModalForWindow(&panel) == REVIEW {
            let Some(index) = picker.current() else {
                picker.show_error("Choose one entry from the list.");
                continue;
            };
            match accept(index, &picker.draft()) {
                Ok(value) => {
                    accepted = Some((index, value));
                    break;
                }
                Err(why) => picker.show_error(why),
            }
        }
        panel.orderOut(None);
        picker.detach();
        self.ivars().in_modal.set(false);
        accepted
    }
}
