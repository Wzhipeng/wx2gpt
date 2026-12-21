//! Text field cells that keep their text vertically centred. A native text
//! field draws its text from the top, so a field as tall as the large pop-up
//! and segmented controls (28 pt) shows its placeholder and typed text
//! higher than theirs. These cells move the text, and the field editor that
//! edits it, down to the middle; the bezel, insets, input methods and
//! keyboard handling stay native.

use objc2::rc::Retained;
use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSCell, NSSecureTextFieldCell, NSTextFieldCell};
use objc2_foundation::{NSRect, NSSize, NSString};

/// The rect the text is drawn and edited in: the native one, moved down so
/// the text's natural height sits in the middle of `bounds`.
fn centered(cell: &NSCell, bounds: NSRect, native: NSRect) -> NSRect {
    let tall = NSRect::new(bounds.origin, NSSize::new(bounds.size.width, 10_000.));
    let natural = cell.cellSizeForBounds(tall).height;
    let shift = ((bounds.size.height - natural) / 2.).max(0.).floor();
    let mut rect = native;
    rect.origin.y += shift;
    rect.size.height = (rect.size.height - shift).max(0.);
    rect
}

define_class!(
    #[unsafe(super(NSTextFieldCell, objc2_app_kit::NSActionCell, NSCell, objc2::runtime::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTCenteredTextCell"]
    pub struct CenteredCell;

    impl CenteredCell {
        #[unsafe(method(drawingRectForBounds:))]
        fn drawing_rect(&self, bounds: NSRect) -> NSRect {
            let native: NSRect = unsafe { msg_send![super(self), drawingRectForBounds: bounds] };
            centered(self, bounds, native)
        }
    }
);

define_class!(
    #[unsafe(super(
        NSSecureTextFieldCell,
        NSTextFieldCell,
        objc2_app_kit::NSActionCell,
        NSCell,
        objc2::runtime::NSObject
    ))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTCenteredSecureCell"]
    pub struct CenteredSecureCell;

    impl CenteredSecureCell {
        #[unsafe(method(drawingRectForBounds:))]
        fn drawing_rect(&self, bounds: NSRect) -> NSRect {
            let native: NSRect = unsafe { msg_send![super(self), drawingRectForBounds: bounds] };
            centered(self, bounds, native)
        }
    }
);

/// An editable, bezeled single-line cell, its text centred; hidden as dots
/// when `secure`.
pub fn new(mtm: MainThreadMarker, secure: bool) -> Retained<NSTextFieldCell> {
    let empty = NSString::from_str("");
    let cell: Retained<NSTextFieldCell> = if secure {
        let cell: Retained<CenteredSecureCell> =
            unsafe { msg_send![CenteredSecureCell::alloc(mtm), initTextCell: &*empty] };
        Retained::into_super(Retained::into_super(cell))
    } else {
        let cell: Retained<CenteredCell> =
            unsafe { msg_send![CenteredCell::alloc(mtm), initTextCell: &*empty] };
        Retained::into_super(cell)
    };
    cell.setEditable(true);
    cell.setSelectable(true);
    cell.setBezeled(true);
    cell.setDrawsBackground(true);
    cell.setScrollable(true);
    cell.setWraps(false);
    cell.setUsesSingleLineMode(true);
    cell
}
