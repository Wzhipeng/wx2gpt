//! The single compact menu bar item: a monochrome template symbol with a
//! short text fallback, a localized tooltip and a VoiceOver label.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAccessibility, NSImage, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::NSString;

use crate::desktop::macos::tr;

const AUTOSAVE: &str = "wx2gpt.status";
/// A chat bubble with text lines, matching the terminal-bubble brand.
const SYMBOLS: [&str; 2] = ["bubble.left.and.text.bubble.right", "text.bubble"];
const FALLBACK: &str = "wx";

pub(in crate::desktop::macos) fn create(mtm: MainThreadMarker) -> Retained<NSStatusItem> {
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    item.setAutosaveName(Some(&NSString::from_str(AUTOSAVE)));
    if let Some(button) = item.button(mtm) {
        let image = SYMBOLS.iter().find_map(|name| {
            NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(name),
                Some(&NSString::from_str("wx2gpt")),
            )
        });
        match image {
            Some(image) => {
                image.setTemplate(true);
                button.setImage(Some(&image));
            }
            None => button.setTitle(&NSString::from_str(FALLBACK)),
        }
    }
    item.setVisible(true);
    item
}

/// Tooltip and VoiceOver label: "wx2gpt" plus the status.
pub(in crate::desktop::macos) fn describe(
    item: &NSStatusItem,
    mtm: MainThreadMarker,
    status: &str,
) {
    if let Some(button) = item.button(mtm) {
        let label = format!("wx2gpt · {}", tr(status));
        button.setToolTip(Some(&NSString::from_str(&label)));
        button.setAccessibilityLabel(Some(&NSString::from_str(&format!(
            "wx2gpt, {}",
            tr(status)
        ))));
    }
}
