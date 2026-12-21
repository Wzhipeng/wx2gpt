//! Builds and lays out one sheet. Text is measured at the sheet's width,
//! so English, Chinese, long paths and lists wrap instead of being cut. The
//! body scrolls when the screen is short; the action bar stays visible and
//! the panel stays on its screen when details open.
//!
//! Buttons and fields only hold weak references to the `SheetView`, which
//! detaches them and clears every secure field before the panel goes away.

use std::cell::{Cell, OnceCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSControl, NSControlTextEditingDelegate, NSFont, NSImage,
    NSImageSymbolConfiguration, NSImageView, NSLineBreakMode, NSPopUpButton, NSScrollView,
    NSTextField, NSTextFieldDelegate, NSView, NSWindow,
};
use objc2_foundation::{NSNotification, NSSize, NSString};

use super::model::{
    bar_positions, body_frame, button_width, Answer, Field, FieldKind, Invalid, Sheet, Tone,
    BUTTON_HEIGHT, INSET, WIDTH,
};
use super::panel::{Body, SheetPanel};
use crate::desktop::macos::localization::say;
use crate::desktop::macos::placement;
use crate::desktop::macos::setup_page::SetupPage;
use crate::desktop::macos::window::form_grid;
use crate::desktop::macos::window::layout::Frame;
use crate::desktop::macos::window::rect;
use crate::desktop::macos::window::style::{self, Palette, Rgb, Type};
use crate::desktop::macos::window::widgets::{inputs, surface, Button, Fill, Kind, Surface};

const FULL: f64 = WIDTH + INSET * 2.;
/// Room for the transparent title bar above the title.
const TOP: f64 = 28.;
/// Space between the body and the actions.
const BAR_GAP: f64 = 16.;
const BAR: f64 = BAR_GAP + BUTTON_HEIGHT + INSET;
/// Every field's visible height, as on the shared form grid.
const FIELD_HEIGHT: f64 = form_grid::CONTROL_H;
const LABEL_COLUMN: f64 = 120.;
/// The tag of Reset, which edits the form and never closes it.
const RESET: isize = 10;

/// One block of the body, placed top to bottom.
enum Item {
    /// Wrapped text and the space above it.
    Text(Retained<NSTextField>, f64),
    Callout {
        card: Retained<Surface>,
        icon: Retained<NSImageView>,
        headline: Retained<NSTextField>,
        body: Retained<NSTextField>,
    },
    Fact(Retained<NSTextField>, Retained<NSTextField>),
    Disclosure(Retained<Button>),
    Details(Retained<Surface>, Retained<NSTextField>),
    Field(usize),
    /// Why the form was refused, when no field is to blame.
    Problem(Retained<NSTextField>),
}

struct SourceLink {
    page: SetupPage,
    button: Retained<Button>,
    hint: Retained<NSTextField>,
    width: f64,
}

struct FieldParts {
    source: Option<SourceLink>,
    kind: FieldKind,
    default: String,
    caption: Retained<NSTextField>,
    control: Retained<NSControl>,
    unit: Option<Retained<NSTextField>>,
    error: Retained<NSTextField>,
}

struct Parts {
    panel: Retained<SheetPanel>,
    root: Retained<Surface>,
    scroll: Retained<NSScrollView>,
    body: Retained<Body>,
    items: Vec<Item>,
    fields: Vec<FieldParts>,
    /// Reset on the left; the safe and the main action on the right.
    leading: Vec<Retained<Button>>,
    trailing: Vec<Retained<Button>>,
}

pub struct Ivars {
    parts: OnceCell<Parts>,
    /// Whether the details are open.
    open: Cell<bool>,
    /// The window the sheet opened over: the dialog it opened from, else
    /// the main window. It is centred over it after every reflow.
    owner: Option<Retained<NSWindow>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTSheet"]
    #[ivars = Ivars]
    pub struct SheetView;

    unsafe impl NSObjectProtocol for SheetView {}

    unsafe impl NSControlTextEditingDelegate for SheetView {
        /// Says at once when a name is too long, without cutting what was
        /// typed (an input method may still be composing it).
        #[unsafe(method(controlTextDidChange:))]
        fn control_text_did_change(&self, note: &NSNotification) {
            let Some(object) = note.object() else {
                return;
            };
            let Some(f) = self.parts().fields.iter().find(|f| {
                let control: &AnyObject = &f.control;
                std::ptr::eq(control, &*object)
            }) else {
                return;
            };
            let message = if let FieldKind::Text(max) = f.kind {
                let text = f.control.stringValue().to_string();
                // A misplaced key must not stay visible in the plain ID field.
                if f.source.as_ref().is_some_and(|s| s.page == SetupPage::Tunnels) && text.contains("sk-") {
                    f.control.abortEditing();
                    f.control.setStringValue(&NSString::from_str(&f.default));
                    self.parts().panel.makeFirstResponder(Some(&f.control));
                    say("Paste your key in field 2. This field takes the Tunnel ID.", "密钥请粘贴到第 2 项。这里需要隧道 ID。").to_owned()
                } else if text.chars().count() > max {
                    super::too_long(max)
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            if f.error.stringValue().to_string() != message {
                f.error.setStringValue(&NSString::from_str(&message));
                self.place();
            }
        }
    }

    unsafe impl NSTextFieldDelegate for SheetView {}

    impl SheetView {
        #[unsafe(method(answer:))]
        fn answer_action(&self, sender: Option<&NSControl>) {
            match sender.map(|s| s.tag()) {
                Some(RESET) => self.reset_fields(),
                Some(code) => self.parts().panel.answer(Answer::from_code(code)),
                None => self.parts().panel.answer(Answer::Safe),
            }
        }

        // Keep the sheet open while the user copies a value from OpenAI.
        #[unsafe(method(openFieldSource:))]
        fn open_field_source(&self, sender: &NSControl) {
            let Ok(index) = usize::try_from(sender.tag()) else {return};
            let Some(field) = self.parts().fields.get(index) else {return};
            let Some(link) = &field.source else {return};
            self.parts().panel.makeFirstResponder(Some(&field.control));
            if !link.page.open() {
                let why = say("Open this page in your browser", "请在浏览器打开此地址");
                self.show_invalid(Some(&Invalid::at(index, format!("{why}\n{}",link.page.url()))));
            }
        }

        #[unsafe(method(disclose:))]
        fn disclose_action(&self, _sender: Option<&NSObject>) {
            self.ivars().open.set(!self.ivars().open.get());
            self.place();
        }
    }
);

fn wrapped(view: &NSView, value: &str, font: &NSFont, color: Rgb) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(value), view.mtm());
    field.setFont(Some(font));
    field.setTextColor(Some(&style::color(color)));
    field.setMaximumNumberOfLines(0);
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    field.setSelectable(true);
    view.addSubview(&field);
    field
}

/// The height `field` needs at `width`; empty text takes none.
fn measure(field: &NSTextField, width: f64) -> f64 {
    if field.stringValue().length() == 0 {
        return 0.;
    }
    field.cell().map_or(18., |c| {
        c.cellSizeForBounds(rect(0., 0., width, 100_000.))
            .height
            .ceil()
    })
}

fn mono() -> Retained<NSFont> {
    NSFont::monospacedSystemFontOfSize_weight(12., 0.)
}

fn tone_look(tone: Tone, p: &Palette) -> (Fill, &'static str, Rgb) {
    match tone {
        Tone::Info => (Fill::Chip, "info.circle.fill", p.body),
        Tone::Ok => (Fill::Tint, "checkmark.circle.fill", p.accent),
        Tone::Warning => (Fill::Caution, "exclamationmark.triangle.fill", p.warning),
        Tone::Danger => (Fill::Alarm, "exclamationmark.octagon.fill", p.danger),
    }
}

impl SheetView {
    fn parts(&self) -> &Parts {
        self.ivars().parts.get().expect("a sheet is built first")
    }

    pub fn build(mtm: MainThreadMarker, sheet: &Sheet) -> Retained<SheetView> {
        // Chosen before the sheet exists, so it is never its own owner.
        let owner = placement::owner(mtm, None);
        let this = Self::alloc(mtm).set_ivars(Ivars {
            parts: OnceCell::new(),
            open: Cell::new(false),
            owner,
        });
        let this: Retained<SheetView> = unsafe { msg_send![super(this), init] };
        let p = style::palette_for(&NSApplication::sharedApplication(mtm).effectiveAppearance());
        style::set_current(p);
        let keys = sheet.keys();
        let panel = SheetPanel::new(mtm, rect(0., 0., FULL, 200.), keys.enter);
        panel.setTitle(&NSString::from_str(&sheet.title));
        let root = Surface::new(mtm, rect(0., 0., FULL, 200.), Fill::Canvas, 0.);
        panel.setContentView(Some(&root));
        let scroll = NSScrollView::initWithFrame(mtm.alloc(), rect(0., 0., FULL, 100.));
        scroll.setDrawsBackground(false);
        scroll.setAutohidesScrollers(true);
        // The body places itself below the transparent title bar; an
        // automatic inset would push it down and cut off its last lines.
        scroll.setAutomaticallyAdjustsContentInsets(false);
        let body = Body::new(mtm, rect(0., 0., FULL, 10.));
        scroll.setDocumentView(Some(&body));
        root.addSubview(&scroll);

        let target: &AnyObject = &this;
        let mut items = Vec::new();
        let title = wrapped(
            &body,
            &sheet.title,
            &NSFont::systemFontOfSize_weight(20., 0.35),
            p.text,
        );
        items.push(Item::Text(title, 0.));
        if !sheet.subtitle.is_empty() {
            items.push(Item::Text(
                wrapped(&body, &sheet.subtitle, &Type::Body.font(), p.body),
                6.,
            ));
        }
        if let Some(c) = &sheet.callout {
            items.push(callout(&body, c.tone, &c.headline, &c.body, &p));
        }
        for f in &sheet.facts {
            let label = wrapped(&body, &f.label, &Type::Caption.font(), p.body);
            let font = if f.exact { mono() } else { Type::Body.font() };
            let value = wrapped(&body, &f.value, &font, p.text);
            if f.exact {
                // Paths and commands wrap anywhere and are never cut.
                value.setLineBreakMode(NSLineBreakMode::ByCharWrapping);
            }
            value.setAccessibilityLabel(Some(&NSString::from_str(&format!(
                "{}: {}",
                f.label, f.value
            ))));
            items.push(Item::Fact(label, value));
        }
        if let Some(d) = &sheet.details {
            let toggle = Button::new(
                mtm,
                Kind::Link,
                &d.label,
                Some("chevron.right"),
                rect(0., 0., 10., 28.),
                target,
                sel!(disclose:),
            );
            body.addSubview(&toggle);
            items.push(Item::Disclosure(toggle));
            let card = surface(&body, rect(0., 0., WIDTH, 10.), Fill::Chip, 8.);
            let text = wrapped(&card, &d.lines.join("\n"), &mono(), p.text);
            text.setLineBreakMode(NSLineBreakMode::ByCharWrapping);
            items.push(Item::Details(card, text));
        }
        let mut fields = Vec::new();
        for (i, f) in sheet.fields.iter().enumerate() {
            fields.push(field(&body, f, i, &this, &p));
            items.push(Item::Field(i));
        }
        items.push(Item::Problem(wrapped(
            &body,
            "",
            &Type::Caption.font(),
            p.danger,
        )));
        if !sheet.note.is_empty() {
            items.push(Item::Text(
                wrapped(&body, &sheet.note, &Type::Caption.font(), p.body),
                14.,
            ));
        }

        let button = |title: &str, kind: Kind, tag: isize| {
            let b = Button::new(
                mtm,
                kind,
                title,
                None,
                rect(0., 0., 10., BUTTON_HEIGHT),
                target,
                sel!(answer:),
            );
            b.setTag(tag);
            root.addSubview(&b);
            b
        };
        let leading: Vec<_> = sheet
            .reset
            .iter()
            .map(|t| button(t, Kind::Secondary, RESET))
            .collect();
        let mut trailing = Vec::new();
        let mut focus: Option<Retained<NSView>> = None;
        if let Some(t) = sheet.safe_title(say("Cancel", "取消")) {
            let safe = button(&t, Kind::Secondary, Answer::Safe.code());
            if keys.focus == Some(Answer::Safe) {
                focus = Some(Retained::into_super(Retained::into_super(
                    Retained::into_super(safe.clone()),
                )));
            }
            trailing.push(safe);
        }
        if let Some((t, intent)) = &sheet.primary {
            let kind = match intent {
                super::Intent::Destructive | super::Intent::Widen => Kind::Destructive,
                _ => Kind::Primary,
            };
            trailing.push(button(t, kind, Answer::Primary.code()));
        }
        // A form starts in its first field.
        if let Some(f) = fields.first() {
            focus = Some(Retained::into_super(f.control.clone()));
        }
        // Tab and Shift-Tab go through the fields, then the buttons, in
        // reading order.
        let order: Vec<&NSView> = fields
            .iter()
            .flat_map(|f| {
                let button = f.source.as_ref().map(|s| -> &NSView { &s.button });
                std::iter::once(&**f.control).chain(button)
            })
            .chain(leading.iter().chain(&trailing).map(|b| -> &NSView { b }))
            .collect();
        inputs::key_loop(&order);
        let parts = Parts {
            panel,
            root,
            scroll,
            body,
            items,
            fields,
            leading,
            trailing,
        };
        if this.ivars().parts.set(parts).is_err() {
            unreachable!("a sheet is built once");
        }
        this.place();
        let parts = this.parts();
        if let Some(view) = &focus {
            parts.panel.setInitialFirstResponder(Some(view));
            parts.panel.makeFirstResponder(Some(view));
        }
        this
    }

    /// Lays out the body for the disclosure state, then sizes the panel to
    /// fit its owner's display and centres it over the owner again.
    fn place(&self) {
        let parts = self.parts();
        let open = self.ivars().open.get();
        let x = INSET;
        let mut y = TOP;
        let mut after_fact = false;
        for item in &parts.items {
            let is_fact = matches!(item, Item::Fact(..));
            match item {
                Item::Text(field, gap) => y = place_text(field, x, y, *gap),
                Item::Problem(field) => y = place_text(field, x, y, 8.),
                Item::Callout {
                    card,
                    icon,
                    headline,
                    body,
                } => {
                    let inner = WIDTH - 58.;
                    let head = measure(headline, inner);
                    let text = measure(body, inner);
                    let gap = if text > 0. { 4. } else { 0. };
                    let h = 12. + head + gap + text + 12.;
                    y += 16.;
                    card.setFrame(rect(x, y, WIDTH, h));
                    // The card itself is not flipped: place from its bottom.
                    icon.setFrame(rect(14., h - 31., 18., 18.));
                    headline.setFrame(rect(44., h - 12. - head, inner, head));
                    body.setFrame(rect(44., 12., inner, text));
                    y += h;
                }
                Item::Fact(label, value) => {
                    let vw = WIDTH - LABEL_COLUMN - 12.;
                    let lh = measure(label, LABEL_COLUMN);
                    let vh = measure(value, vw).max(18.);
                    y += if after_fact { 8. } else { 16. };
                    label.setFrame(rect(x, y + 1., LABEL_COLUMN, lh));
                    value.setFrame(rect(x + LABEL_COLUMN + 12., y, vw, vh));
                    y += vh.max(lh);
                }
                Item::Disclosure(toggle) => {
                    toggle.set_symbol(Some(if open {
                        "chevron.down"
                    } else {
                        "chevron.right"
                    }));
                    y += 12.;
                    toggle.setFrame(rect(x - 8., y, toggle.content_width() + 24., 28.));
                    y += 28.;
                }
                Item::Details(card, text) => {
                    card.setHidden(!open);
                    if open {
                        let th = measure(text, WIDTH - 24.);
                        y += 4.;
                        card.setFrame(rect(x, y, WIDTH, th + 20.));
                        text.setFrame(rect(12., 10., WIDTH - 24., th));
                        y += th + 20.;
                    }
                }
                Item::Field(i) => {
                    y = place_field(&parts.fields[*i], x, y);
                }
            }
            after_fact = is_fact;
        }
        let content = y + 12.;
        let owner = self.ivars().owner.as_deref();
        let screen = placement::visible_area(self.mtm(), owner).map_or(900., |f| f.h);
        let (shown, scrolls) = body_frame(content, BAR, screen);
        parts.body.setFrameSize(NSSize::new(FULL, content));
        parts.scroll.setFrame(rect(0., BAR - 8., FULL, shown + 8.));
        parts.scroll.setHasVerticalScroller(scrolls);
        let widths = |buttons: &[Retained<Button>]| -> Vec<f64> {
            buttons
                .iter()
                .map(|b| button_width(b.content_width()))
                .collect()
        };
        let (lead, trail) = bar_positions(&widths(&parts.leading), &widths(&parts.trailing));
        for (b, (bx, w)) in parts
            .leading
            .iter()
            .zip(lead)
            .chain(parts.trailing.iter().zip(trail))
        {
            b.setFrame(rect(bx, INSET, w, BUTTON_HEIGHT));
        }
        let height = shown + BAR;
        parts.panel.setContentSize(NSSize::new(FULL, height));
        parts.root.setFrame(rect(0., 0., FULL, height));
        placement::center(&parts.panel, owner);
    }

    fn reset_fields(&self) {
        for f in &self.parts().fields {
            match f.control.downcast_ref::<NSPopUpButton>() {
                Some(pop) => pop.selectItemAtIndex(f.default.parse().unwrap_or(0)),
                None => f.control.setStringValue(&NSString::from_str(&f.default)),
            }
        }
        self.show_invalid(None);
    }

    /// Every field's value: text as typed, a choice as its index.
    pub fn values(&self) -> Vec<String> {
        self.parts()
            .fields
            .iter()
            .map(|f| match f.control.downcast_ref::<NSPopUpButton>() {
                Some(pop) => pop.indexOfSelectedItem().to_string(),
                None => f.control.stringValue().to_string(),
            })
            .collect()
    }

    /// Shows why a form was refused under its field, or under the form,
    /// and scrolls it into view.
    pub fn show_invalid(&self, invalid: Option<&Invalid>) {
        let parts = self.parts();
        let empty = NSString::from_str("");
        for f in &parts.fields {
            f.error.setStringValue(&empty);
        }
        let problem = parts.items.iter().find_map(|i| match i {
            Item::Problem(p) => Some(p),
            _ => None,
        });
        if let Some(problem) = problem {
            problem.setStringValue(&empty);
        }
        let mut shown: Option<Retained<NSView>> = None;
        if let Some(invalid) = invalid {
            let why = NSString::from_str(&invalid.why);
            match (invalid.field.and_then(|i| parts.fields.get(i)), problem) {
                (Some(f), _) => {
                    f.error.setStringValue(&why);
                    parts.panel.makeFirstResponder(Some(&f.control));
                    shown = Some(Retained::into_super(f.error.clone()).into_super());
                }
                (None, Some(problem)) => {
                    problem.setStringValue(&why);
                    shown = Some(Retained::into_super(problem.clone()).into_super());
                }
                (None, None) => {}
            }
        }
        self.place();
        if let Some(view) = shown {
            view.scrollRectToVisible(view.bounds());
        }
    }

    pub fn run(&self) -> Answer {
        let app = NSApplication::sharedApplication(self.mtm());
        Answer::from_code(super::run_modal(&app, &self.parts().panel))
    }

    /// Clears secrets, drops the weak references to this object and closes.
    pub fn close(&self) {
        let parts = self.parts();
        for f in &parts.fields {
            if let Some(link) = &f.source {
                unsafe { link.button.setTarget(None) };
            }
            if f.kind == FieldKind::Secure {
                f.control.setStringValue(&NSString::from_str(""));
            }
            if let Some(field) = f.control.downcast_ref::<NSTextField>() {
                unsafe { field.setDelegate(None) };
            }
        }
        let toggles = parts.items.iter().filter_map(|i| match i {
            Item::Disclosure(b) => Some(b),
            _ => None,
        });
        for b in parts.leading.iter().chain(&parts.trailing).chain(toggles) {
            unsafe { b.setTarget(None) };
        }
        parts.panel.orderOut(None);
        parts.panel.close();
    }
}

fn callout(body: &Body, tone: Tone, headline: &str, text: &str, p: &Palette) -> Item {
    let (fill, icon_name, tint) = tone_look(tone, p);
    let card = surface(body, rect(0., 0., WIDTH, 10.), fill, 10.);
    let icon = NSImageView::new(body.mtm());
    icon.setImage(
        NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str(icon_name),
            None,
        )
        .as_deref(),
    );
    icon.setSymbolConfiguration(Some(
        &NSImageSymbolConfiguration::configurationWithPointSize_weight(14., 0.23),
    ));
    icon.setContentTintColor(Some(&style::color(tint)));
    card.addSubview(&icon);
    let headline = wrapped(
        &card,
        headline,
        &NSFont::systemFontOfSize_weight(14., 0.3),
        p.text,
    );
    let body = wrapped(&card, text, &Type::Body.font(), p.text);
    Item::Callout {
        card,
        icon,
        headline,
        body,
    }
}

/// A labeled control with its unit and an error line under it.
fn field(body: &Body, f: &Field, index: usize, delegate: &SheetView, p: &Palette) -> FieldParts {
    let mtm = body.mtm();
    let caption = if f.guide.is_some() {
        wrapped(body, &f.label, &Type::Name.font(), p.text)
    } else {
        wrapped(body, &f.label, &Type::Caption.font(), p.body)
    };
    let control: Retained<NSControl> = match &f.kind {
        FieldKind::Choice(titles) => {
            let chosen = f.value.parse().unwrap_or(0);
            let frame = rect(0., 0., 10., FIELD_HEIGHT);
            let pop = inputs::dropdown(mtm, frame, titles, chosen, &f.label);
            Retained::into_super(Retained::into_super(pop))
        }
        kind => {
            let secure = *kind == FieldKind::Secure;
            let text = inputs::text(mtm, secure, &f.value, &f.placeholder, &f.label);
            unsafe { text.setDelegate(Some(ProtocolObject::from_ref(delegate))) };
            Retained::into_super(text)
        }
    };
    body.addSubview(&control);
    let unit = match &f.kind {
        FieldKind::Number(unit) => Some(wrapped(body, unit, &Type::Body.font(), p.body)),
        _ => None,
    };
    let source = f.guide.as_ref().map(|g| {
        let width = crate::desktop::macos::window::button_width(g.link, true);
        let button = Button::new(
            mtm,
            Kind::Link,
            g.link,
            Some("arrow.up.right"),
            rect(0., 0., width, 28.),
            delegate,
            sel!(openFieldSource:),
        );
        button.setTag(index as isize);
        button.setToolTip(Some(&NSString::from_str(g.page.url())));
        body.addSubview(&button);
        SourceLink {
            page: g.page,
            button,
            width,
            hint: wrapped(body, g.hint, &Type::Caption.font(), p.body),
        }
    });
    FieldParts {
        source,
        kind: f.kind.clone(),
        default: f.default.clone(),
        caption,
        control,
        unit,
        error: wrapped(body, "", &Type::Caption.font(), p.danger),
    }
}

/// Places wrapped text `gap` below `y`, or hides it when empty.
fn place_text(field: &NSTextField, x: f64, y: f64, gap: f64) -> f64 {
    let h = measure(field, WIDTH);
    field.setHidden(h == 0.);
    if h == 0. {
        return y;
    }
    field.setFrame(rect(x, y + gap, WIDTH, h));
    y + gap + h
}

/// Places a field from `y` down and returns the next free `y`.
fn place_field(f: &FieldParts, x: f64, mut y: f64) -> f64 {
    y += 16.;
    if let Some(link) = &f.source {
        let label_w = WIDTH - link.width - 10.;
        let ch = measure(&f.caption, label_w);
        let row_h = ch.max(28.);
        f.caption
            .setFrame(rect(x, y + (row_h - ch) / 2., label_w, ch));
        link.button
            .setFrame(rect(x + WIDTH - link.width, y, link.width, row_h));
        y = place_text(&link.hint, x, y + row_h, 1.) + 8.;
    } else {
        let ch = measure(&f.caption, WIDTH);
        f.caption.setFrame(rect(x, y, WIDTH, ch));
        y += ch + 6.;
    }
    let width = match &f.kind {
        FieldKind::Number(_) => 96.,
        FieldKind::Choice(_) => 300.,
        _ => WIDTH,
    };
    // Pop-ups paint exactly their frame; text fields paint their bezel
    // 1 pt outside it. Both show the same visible rect, under the caption.
    let visible = Frame::new(x, y, width, FIELD_HEIGHT);
    let frame = match &f.kind {
        FieldKind::Choice(_) => visible,
        _ => form_grid::text_field(visible),
    };
    f.control.setFrame(rect(frame.x, frame.y, frame.w, frame.h));
    if let Some(unit) = &f.unit {
        let uw = WIDTH - width - 10.;
        let uh = measure(unit, uw);
        unit.setFrame(rect(x + width + 10., y + (FIELD_HEIGHT - uh) / 2., uw, uh));
    }
    y += FIELD_HEIGHT;
    let eh = measure(&f.error, WIDTH);
    f.error.setHidden(eh == 0.);
    if eh > 0. {
        f.error.setFrame(rect(x, y + 4., WIDTH, eh));
        y += eh + 4.;
    }
    y
}
