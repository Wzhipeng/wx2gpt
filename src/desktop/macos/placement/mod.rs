//! Where in-app dialogs open: centred over the window they belong to, on
//! that window's display, clear of the menu bar and the Dock.
//!
//! The owner is chosen when a dialog opens: the dialog already running
//! (a sheet over the picker), else the key or main window, else any visible
//! wx2gpt window. With none (the app is in the menu bar only), the dialog is
//! centred on the visible area of the main display. System prompts are not
//! moved.

mod math;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSScreen, NSWindow, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect};

use super::window::layout::Frame;
pub use math::{centered, display_for};

/// Smallest window that counts as an owner (the app's own windows are all
/// larger), so a tooltip or status item window never is one.
const MIN_OWNER: (f64, f64) = (200., 150.);

fn to_frame(r: NSRect) -> Frame {
    Frame::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

fn screens(mtm: MainThreadMarker) -> Vec<(Frame, Frame)> {
    NSScreen::screens(mtm)
        .iter()
        .map(|s| (to_frame(s.frame()), to_frame(s.visibleFrame())))
        .collect()
}

fn can_own(window: &NSWindow, dialog: Option<&NSWindow>) -> bool {
    let f = window.frame().size;
    window.isVisible()
        && !window.isMiniaturized()
        && window.styleMask().contains(NSWindowStyleMask::Titled)
        && f.width >= MIN_OWNER.0
        && f.height >= MIN_OWNER.1
        && dialog.is_none_or(|d| !std::ptr::eq(d, window))
}

/// The window a new `dialog` belongs to, if any is visible.
pub fn owner(mtm: MainThreadMarker, dialog: Option<&NSWindow>) -> Option<Retained<NSWindow>> {
    let app = NSApplication::sharedApplication(mtm);
    [app.modalWindow(), app.keyWindow(), app.mainWindow()]
        .into_iter()
        .flatten()
        .find(|w| can_own(w, dialog))
        .or_else(|| app.orderedWindows().iter().find(|w| can_own(w, dialog)))
}

/// The visible area of the display `owner` is on, or the main display's.
pub fn visible_area(mtm: MainThreadMarker, owner: Option<&NSWindow>) -> Option<Frame> {
    match owner {
        Some(o) => display_for(to_frame(o.frame()), &screens(mtm)),
        None => NSScreen::mainScreen(mtm).map(|s| to_frame(s.visibleFrame())),
    }
}

/// Moves `dialog`, at its final size, to the centre of `owner` (or of the
/// main display's visible area), keeping it fully on that display.
pub fn center(dialog: &NSWindow, owner: Option<&NSWindow>) {
    let mtm = dialog.mtm();
    let Some(visible) = visible_area(mtm, owner) else {
        dialog.center();
        return;
    };
    let anchor = owner.map_or(visible, |o| to_frame(o.frame()));
    let size = dialog.frame().size;
    let (x, y) = centered(size.width, size.height, anchor, visible);
    dialog.setFrameOrigin(NSPoint::new(x, y));
}
