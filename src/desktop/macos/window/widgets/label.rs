//! Text in the app's type scale and colors. Labels truncate with a tooltip
//! that carries the full text.

use objc2::rc::Retained;
use objc2::MainThreadOnly;
use objc2_app_kit::{NSLineBreakMode, NSTextField, NSView};
use objc2_foundation::{NSRect, NSString};

use crate::desktop::macos::window::style::{self, Rgb, Type};

/// One line, cut with "…" when it does not fit.
pub fn label(
    view: &NSView,
    value: &str,
    frame: NSRect,
    ty: Type,
    color: Rgb,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(value), view.mtm());
    field.setFrame(frame);
    field.setFont(Some(&ty.font()));
    field.setTextColor(Some(&style::color(color)));
    field.setUsesSingleLineMode(true);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field.setToolTip(Some(&NSString::from_str(value)));
    view.addSubview(&field);
    field
}

/// Up to `lines` lines wrapped at words; only text beyond the last line
/// is cut with "…".
pub fn wrapping(
    view: &NSView,
    value: &str,
    frame: NSRect,
    ty: Type,
    color: Rgb,
    lines: isize,
) -> Retained<NSTextField> {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(value), view.mtm());
    field.setFrame(frame);
    field.setFont(Some(&ty.font()));
    field.setTextColor(Some(&style::color(color)));
    field.setMaximumNumberOfLines(lines);
    field.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    if let Some(cell) = field.cell() {
        cell.setWraps(true);
        cell.setTruncatesLastVisibleLine(true);
    }
    view.addSubview(&field);
    field
}

/// How far below the top of a label's frame the middle of its capital
/// letters is. Labels draw their text from the top whatever the frame's
/// height, so this is what lines a label up with an icon or a control.
pub fn cap_middle(ty: Type) -> f64 {
    let font = ty.font();
    font.ascender() - font.capHeight() / 2.
}

/// A label frame of `ty` text whose capital letters are centred on `y`.
pub fn line_centered_on(x: f64, y: f64, w: f64, ty: Type) -> NSRect {
    let h = ty.line();
    NSRect::new(
        objc2_foundation::NSPoint::new(x, (y + cap_middle(ty) - h).round()),
        objc2_foundation::NSSize::new(w, h),
    )
}

/// Wrapped text centred vertically in `area`: one line sits in the middle
/// of a two-line box instead of at its top.
pub fn wrapping_centered(
    view: &NSView,
    value: &str,
    area: NSRect,
    ty: Type,
    color: Rgb,
    lines: isize,
) -> Retained<NSTextField> {
    let field = wrapping(view, value, area, ty, color, lines);
    let needed = field.cell().map_or(area.size.height, |c| {
        let tall = NSRect::new(
            area.origin,
            objc2_foundation::NSSize::new(area.size.width.max(1.), 100_000.),
        );
        c.cellSizeForBounds(tall).height.ceil()
    });
    let h = needed.min(area.size.height);
    let mut frame = area;
    frame.origin.y += ((area.size.height - h) / 2.).floor();
    frame.size.height = h;
    field.setFrame(frame);
    field
}
