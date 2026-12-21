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
