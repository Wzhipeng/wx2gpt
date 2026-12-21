//! The sheet's window and its scrolling body.
//!
//! Esc and Return are handled by the panel itself, not by button key
//! equivalents: an AppKit button answers only one key, and a notice needs
//! both. Esc always answers `Safe`. Return answers only the benign primary
//! action, if the sheet has one. While an input method is composing text
//! (Chinese, for example), both keys belong to the input method.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSModalResponse, NSPanel,
    NSRequestUserAttentionType, NSResponder, NSTextInputClient, NSTextView, NSView, NSWindow,
    NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_foundation::{NSObject, NSRect};

use super::model::Answer;

const ESCAPE: u16 = 53;
const RETURN: u16 = 36;
const ENTER: u16 = 76;

pub struct PanelIvars {
    /// The answer Return gives, if any.
    enter: Cell<Option<Answer>>,
}

define_class!(
    #[unsafe(super(NSPanel, NSWindow, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTSheetPanel"]
    #[ivars = PanelIvars]
    pub struct SheetPanel;

    impl SheetPanel {
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            self.key(event) || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        /// Esc that reached the window another way, such as ⌘. .
        #[unsafe(method(cancelOperation:))]
        fn cancel_operation(&self, _sender: Option<&AnyObject>) {
            self.answer(Answer::Safe);
        }
    }
);

impl SheetPanel {
    pub fn new(
        mtm: MainThreadMarker,
        frame: NSRect,
        enter: Option<Answer>,
    ) -> Retained<SheetPanel> {
        let this = Self::alloc(mtm).set_ivars(PanelIvars {
            enter: Cell::new(enter),
        });
        let panel: Retained<SheetPanel> = unsafe {
            msg_send![
                super(this),
                initWithContentRect: frame,
                styleMask: NSWindowStyleMask::Titled | NSWindowStyleMask::FullSizeContentView,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        unsafe { panel.setReleasedWhenClosed(false) };
        // A panel hides when the app is in the background by default; a
        // modal one must stay visible, or the app waits on a hidden window.
        panel.setHidesOnDeactivate(false);
        panel.setTitlebarAppearsTransparent(true);
        panel.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        panel
    }

    /// Answers Esc and Return; any other key goes on to AppKit.
    fn key(&self, event: &NSEvent) -> bool {
        let modified = event.modifierFlags().intersects(
            NSEventModifierFlags::Command
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option,
        );
        if modified || self.composing() {
            return false;
        }
        let answer = match event.keyCode() {
            ESCAPE => Some(Answer::Safe),
            RETURN | ENTER => self.ivars().enter.get(),
            _ => None,
        };
        if let Some(answer) = answer {
            self.answer(answer);
        }
        answer.is_some()
    }

    pub fn answer(&self, answer: Answer) {
        NSApplication::sharedApplication(self.mtm()).stopModalWithCode(answer.code());
    }

    /// True while an input method has marked, uncommitted text.
    fn composing(&self) -> bool {
        self.firstResponder()
            .and_then(|r| r.downcast::<NSTextView>().ok())
            .is_some_and(|text| text.hasMarkedText())
    }
}

define_class!(
    /// A flipped document view, so the body lays out from the top.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTSheetBody"]
    pub struct Body;

    impl Body {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl Body {
    pub fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Body> {
        unsafe { msg_send![Self::alloc(mtm), initWithFrame: frame] }
    }
}

/// Runs `window` modally without taking focus from another app: if wx2gpt
/// is in the background (a slow result arrived), the Dock icon bounces
/// once and the window waits, visible, until the user comes back.
pub(in crate::desktop::macos) fn run_modal(
    app: &NSApplication,
    window: &NSWindow,
) -> NSModalResponse {
    if !app.isActive() {
        app.requestUserAttention(NSRequestUserAttentionType::InformationalRequest);
    }
    app.runModalForWindow(window)
}
