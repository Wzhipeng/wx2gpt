//! Page building blocks in the app's style: text, grouped surfaces, icon
//! tiles and buttons. Colors come from the palette of the current render.

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSBox, NSBoxType, NSColor, NSImage, NSImageSymbolConfiguration, NSImageView, NSTextField,
    NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::style::{self, Type, SURFACE_RADIUS};
use super::widgets::{self, surface, Button, Fill, Kind, Role, Surface};
use super::Controller;
use crate::desktop::macos::tr;

pub(crate) fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

/// One line of primary text at `size` points.
pub(in crate::desktop::macos) fn text(
    view: &NSView,
    value: &str,
    frame: NSRect,
    size: f64,
    weight: f64,
) -> Retained<NSTextField> {
    let field = widgets::label(view, value, frame, Type::Body, style::current().text);
    field.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize_weight(
        size, weight,
    )));
    field
}

/// The height `value` needs when wrapped at `width` in `ty`.
pub(in crate::desktop::macos) fn text_height(
    mtm: objc2::MainThreadMarker,
    value: &str,
    ty: Type,
    width: f64,
) -> f64 {
    if value.is_empty() {
        return 0.;
    }
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(value), mtm);
    field.setFont(Some(&ty.font()));
    field.cell().map_or(ty.line(), |c| {
        c.cellSizeForBounds(rect(0., 0., width.max(1.), 100_000.))
            .height
            .ceil()
    })
}

/// One line of secondary text.
pub(in crate::desktop::macos) fn caption(
    view: &NSView,
    value: &str,
    frame: NSRect,
) -> Retained<NSTextField> {
    widgets::label(view, value, frame, Type::Caption, style::current().body)
}

/// Wrapped secondary text.
pub(in crate::desktop::macos) fn paragraph(view: &NSView, value: &str, frame: NSRect) {
    widgets::wrapping(view, value, frame, Type::Body, style::current().body, 4);
}

/// A grouped white surface with a hairline border.
pub(in crate::desktop::macos) fn card(view: &NSView, frame: NSRect) -> Retained<Surface> {
    surface(view, frame, Fill::Surface, SURFACE_RADIUS)
}

pub(in crate::desktop::macos) fn rule(view: &NSView, frame: NSRect) {
    let line = NSBox::new(view.mtm());
    line.setBoxType(NSBoxType::Separator);
    line.setFrame(frame);
    view.addSubview(&line);
}

pub(in crate::desktop::macos) fn symbol(
    view: &NSView,
    name: &str,
    frame: NSRect,
    size: f64,
    tint: &NSColor,
) {
    let Some(icon) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    ) else {
        return;
    };
    let image = NSImageView::new(view.mtm());
    image.setImage(Some(&icon));
    image.setSymbolConfiguration(Some(
        &NSImageSymbolConfiguration::configurationWithPointSize_weight(size, 0.23),
    ));
    image.setContentTintColor(Some(tint));
    image.setFrame(frame);
    view.addSubview(&image);
}

/// A 36 pt rounded tile with a symbol in a color role, for rows and cards.
pub(in crate::desktop::macos) fn tile(view: &NSView, name: &str, x: f64, y: f64, role: Role) {
    let frame = rect(x, y, 36., 36.);
    surface(view, frame, Fill::Wash(role, 0.13), 10.);
    let p = style::current();
    symbol(view, name, frame, 15., &style::color(role.rgb(&p)));
}

/// Page actions: the title (localized here), an optional symbol, its kind.
pub(in crate::desktop::macos) struct Action {
    pub title: &'static str,
    pub symbol: Option<&'static str>,
    pub kind: Kind,
    pub action: Sel,
    pub enabled: bool,
}

impl Controller {
    /// A secondary button; most dialogs and rows use this.
    pub(in crate::desktop::macos) fn button(
        &self,
        view: &NSView,
        title: &str,
        action: Sel,
        frame: NSRect,
        enabled: bool,
    ) -> Retained<Button> {
        self.styled_button(view, Kind::Secondary, title, None, action, frame, enabled)
    }

    /// A button of any kind; `title` is localized here.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::desktop::macos) fn styled_button(
        &self,
        view: &NSView,
        kind: Kind,
        title: &str,
        symbol: Option<&'static str>,
        action: Sel,
        frame: NSRect,
        enabled: bool,
    ) -> Retained<Button> {
        let button = Button::new(
            self.mtm(),
            kind,
            tr(title),
            symbol,
            frame,
            self.target(),
            action,
        );
        button.setEnabled(enabled);
        view.addSubview(&button);
        button
    }

    /// A button for one `Action`.
    pub(in crate::desktop::macos) fn action_button(
        &self,
        view: &NSView,
        a: &Action,
        frame: NSRect,
    ) -> Retained<Button> {
        self.styled_button(view, a.kind, a.title, a.symbol, a.action, frame, a.enabled)
    }
}

/// A width that fits a localized button title, an optional icon and padding.
pub(in crate::desktop::macos) fn button_width(title: &str, symbol: bool) -> f64 {
    let chars: f64 = tr(title)
        .chars()
        .map(|c| if c.is_ascii() { 7.4 } else { 13.4 })
        .sum();
    (chars + if symbol { 21. } else { 0. } + 34.)
        .max(84.)
        .round()
}
