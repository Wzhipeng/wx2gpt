//! Copying instructions that hold a one-time code: only on an explicit
//! click, marked transient and concealed for clipboard managers, and
//! removed after a short while if nothing else was copied since.

use std::time::{Duration, Instant};

use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSArray, NSData, NSString};

/// How long a copy stays on the clipboard.
const KEEP: Duration = Duration::from_secs(120);
/// Markers from nspasteboard.org that clipboard managers honour.
const MARKERS: [&str; 2] = [
    "org.nspasteboard.TransientType",
    "org.nspasteboard.ConcealedType",
];

#[derive(Default)]
pub(super) struct Transient {
    /// The clipboard's change count right after our copy, and when to
    /// remove it.
    held: Option<(isize, Instant)>,
}

impl Transient {
    pub(super) fn copy(&mut self, text: &str) -> bool {
        self.wipe();
        let board = NSPasteboard::generalPasteboard();
        let string = unsafe { NSPasteboardTypeString };
        let markers: Vec<_> = MARKERS.iter().map(|m| NSString::from_str(m)).collect();
        let mut types: Vec<&NSString> = vec![string];
        types.extend(markers.iter().map(|m| &**m));
        // SAFETY: no owner object; the data is set right below.
        unsafe { board.declareTypes_owner(&NSArray::from_slice(&types), None) };
        let ours = board.changeCount();
        // The markers first: without them the text is never put there.
        let empty = NSData::new();
        let marked = markers
            .iter()
            .all(|m| board.setData_forType(Some(&empty), m));
        if !marked || !board.setString_forType(&NSString::from_str(text), string) {
            if board.changeCount() == ours {
                board.clearContents();
            }
            return false;
        }
        self.held = Some((board.changeCount(), Instant::now() + KEEP));
        true
    }

    /// Removes the copy once its time is up.
    pub(super) fn expire(&mut self) {
        if self.held.is_some_and(|(_, until)| Instant::now() >= until) {
            self.wipe();
        }
    }

    /// Removes the copy now, unless something else was copied since.
    pub(super) fn wipe(&mut self) {
        if let Some((count, _)) = self.held.take() {
            let board = NSPasteboard::generalPasteboard();
            if board.changeCount() == count {
                board.clearContents();
            }
        }
    }
}
