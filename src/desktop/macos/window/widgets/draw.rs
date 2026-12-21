//! Small drawing helpers for custom views: rounded fills, text and tinted
//! SF Symbols. Only called from `drawRect:`.

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2_app_kit::{
    NSAttributedStringNSStringDrawing, NSBezierPath, NSColor, NSFont, NSFontAttributeName,
    NSForegroundColorAttributeName, NSImage, NSImageSymbolConfiguration,
};
use objc2_foundation::{NSAttributedString, NSDictionary, NSPoint, NSRect, NSSize, NSString};

pub fn rounded(frame: NSRect, radius: f64) -> Retained<NSBezierPath> {
    NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(frame, radius, radius)
}

pub fn fill(frame: NSRect, radius: f64, color: &NSColor) {
    color.setFill();
    rounded(frame, radius).fill();
}

/// A one-point border inside `frame`.
pub fn stroke(frame: NSRect, radius: f64, color: &NSColor) {
    let inner = NSRect::new(
        NSPoint::new(frame.origin.x + 0.5, frame.origin.y + 0.5),
        NSSize::new(frame.size.width - 1., frame.size.height - 1.),
    );
    color.setStroke();
    let path = rounded(inner, radius);
    path.setLineWidth(1.);
    path.stroke();
}

pub fn styled(text: &str, font: &NSFont, color: &NSColor) -> Retained<NSAttributedString> {
    let keys = unsafe { [NSFontAttributeName, NSForegroundColorAttributeName] };
    let values: [&AnyObject; 2] = [font.as_ref(), color.as_ref()];
    let attributes = NSDictionary::from_slices(&keys, &values);
    unsafe {
        NSAttributedString::initWithString_attributes(
            NSAttributedString::alloc(),
            &NSString::from_str(text),
            Some(&attributes),
        )
    }
}

/// Draws `text` with its left edge at `x`, centered vertically in `frame`.
/// Returns the drawn width.
pub fn text_at(text: &NSAttributedString, x: f64, frame: NSRect) -> f64 {
    let size = text.size();
    let y = frame.origin.y + ((frame.size.height - size.height) / 2.).round();
    text.drawAtPoint(NSPoint::new(x, y));
    size.width
}

/// An SF Symbol drawn in one color.
pub fn symbol(name: &str, points: f64, color: &NSColor) -> Option<Retained<NSImage>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(points, 0.23)
        .configurationByApplyingConfiguration(
            &NSImageSymbolConfiguration::configurationWithHierarchicalColor(color),
        );
    image.imageWithSymbolConfiguration(&config)
}

/// Draws a symbol centered at `(cx, cy)`; returns its width.
pub fn symbol_at(image: &NSImage, cx: f64, cy: f64) -> f64 {
    let size = image.size();
    image.drawInRect(NSRect::new(
        NSPoint::new(
            (cx - size.width / 2.).round(),
            (cy - size.height / 2.).round(),
        ),
        size,
    ));
    size.width
}
