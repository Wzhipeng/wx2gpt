use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::MainThreadOnly;
use objc2_app_kit::{
    NSBox, NSBoxType, NSButton, NSColor, NSFont, NSImage, NSImageSymbolConfiguration, NSImageView,
    NSLineBreakMode, NSTextField, NSTitlePosition, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::{ns, Controller};

pub(crate) fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
}

pub(in crate::desktop::macos) fn text(
    view: &NSView,
    value: &str,
    frame: NSRect,
    size: f64,
    weight: f64,
) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&NSString::from_str(value), view.mtm());
    field.setFrame(frame);
    field.setFont(Some(&NSFont::systemFontOfSize_weight(size, weight)));
    field.setUsesSingleLineMode(true);
    field.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    field.setToolTip(Some(&NSString::from_str(value)));
    view.addSubview(&field);
    field
}

pub(in crate::desktop::macos) fn caption(
    view: &NSView,
    value: &str,
    frame: NSRect,
) -> Retained<NSTextField> {
    let field = text(view, value, frame, 12., 0.);
    field.setTextColor(Some(&NSColor::secondaryLabelColor()));
    field
}

pub(in crate::desktop::macos) fn paragraph(view: &NSView, value: &str, frame: NSRect) {
    let field = NSTextField::wrappingLabelWithString(&NSString::from_str(value), view.mtm());
    field.setFrame(frame);
    field.setFont(Some(&NSFont::systemFontOfSize(13.)));
    field.setTextColor(Some(&NSColor::secondaryLabelColor()));
    view.addSubview(&field);
}

pub(in crate::desktop::macos) fn background(
    view: &NSView,
    frame: NSRect,
    radius: f64,
    fill: &NSColor,
) {
    let panel = NSBox::new(view.mtm());
    panel.setBoxType(NSBoxType::Custom);
    panel.setTitlePosition(NSTitlePosition::NoTitle);
    panel.setBorderWidth(0.);
    panel.setCornerRadius(radius);
    panel.setFillColor(fill);
    panel.setFrame(frame);
    view.addSubview(&panel);
}

pub(in crate::desktop::macos) fn card(view: &NSView, frame: NSRect) {
    background(
        view,
        frame,
        14.,
        &NSColor::labelColor().colorWithAlphaComponent(0.042),
    );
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
        &NSImageSymbolConfiguration::configurationWithPointSize_weight(size, 0.18),
    ));
    image.setContentTintColor(Some(tint));
    image.setFrame(frame);
    view.addSubview(&image);
}

pub(in crate::desktop::macos) fn tile(view: &NSView, name: &str, x: f64, y: f64, tint: &NSColor) {
    let frame = rect(x, y, 36., 36.);
    background(view, frame, 10., &tint.colorWithAlphaComponent(0.12));
    symbol(view, name, frame, 16., tint);
}

impl Controller {
    pub(in crate::desktop::macos) fn button(
        &self,
        view: &NSView,
        title: &str,
        action: Sel,
        frame: NSRect,
        enabled: bool,
    ) -> Retained<NSButton> {
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &ns(title),
                Some(self.target()),
                Some(action),
                self.mtm(),
            )
        };
        button.setEnabled(enabled);
        button.setFrame(frame);
        view.addSubview(&button);
        button
    }
}
