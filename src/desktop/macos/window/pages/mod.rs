//! Window pages. Each one draws into the frames from `layout`, so it reflows
//! at any window size.
mod conversations;
mod dot;
mod guide;
mod settings;

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSFont, NSPasteboard, NSPasteboardTypeString, NSSwitch, NSView,
};
use objc2_foundation::{NSRect, NSString};

use super::controls::rect;
use crate::desktop::macos::{localization, ns, Controller};

pub(in crate::desktop::macos) use settings::NOTIFY_EXAMPLE;

pub(in crate::desktop::macos) struct CopiedButton {
    button: Retained<NSButton>,
    title: Retained<objc2_foundation::NSString>,
    at: std::time::Instant,
}

/// Values a user may copy from the window: phone commands and the fixed
/// local notification example. Nothing else reaches the pasteboard here.
fn copyable(value: &str) -> bool {
    value.starts_with('/') || value == "菜单" || value == NOTIFY_EXAMPLE
}

impl Controller {
    pub(in crate::desktop::macos) fn restore_copy_button(&self, force: bool) {
        let mut last = self.ivars().copied.borrow_mut();
        if let Some(copy) = last.take_if(|copy| force || copy.at.elapsed().as_secs() >= 2) {
            copy.button.setTitle(&copy.title);
            copy.button.setEnabled(true);
        }
    }

    /// A monospaced button that copies its own title.
    fn command(&self, view: &NSView, value: &str, frame: NSRect) -> Retained<NSButton> {
        let button = self.button(view, value, sel!(copyCommand:), frame, true);
        button.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.5, 0.12)));
        button.setToolTip(Some(&NSString::from_str(&format!(
            "{}: {value}",
            localization::tr("Copy command")
        ))));
        button
    }

    /// Copies a command. The button reads "Copied" for two seconds.
    pub(in crate::desktop::macos) fn copy_command(&self, button: &NSButton) {
        let command = button.title();
        let shown = command.to_string();
        // The notification example is shown by a short title; copy the full command.
        let value = match button.tag() {
            settings::NOTIFY_COPY_TAG => NOTIFY_EXAMPLE.to_owned(),
            _ => shown,
        };
        if !copyable(&value) {
            return;
        }
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if board.setString_forType(&NSString::from_str(&value), unsafe {
            NSPasteboardTypeString
        }) {
            button.setTitle(&ns("Copied"));
            button.setEnabled(false);
            self.restore_copy_button(true);
            *self.ivars().copied.borrow_mut() = Some(CopiedButton {
                button: button.retain(),
                title: command,
                at: std::time::Instant::now(),
            });
        }
    }

    fn switch(
        &self,
        view: &NSView,
        (x, y): (f64, f64),
        title: &str,
        action: Sel,
        enabled: bool,
        checked: bool,
    ) {
        let toggle = NSSwitch::initWithFrame(self.mtm().alloc(), rect(x, y, 42., 24.));
        toggle.setState(isize::from(checked));
        toggle.setEnabled(enabled);
        toggle.setAccessibilityLabel(Some(&ns(title)));
        unsafe {
            toggle.setTarget(Some(self.target()));
            toggle.setAction(Some(action));
        }
        view.addSubview(&toggle);
    }
}
