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
    NSAccessibility, NSButton, NSPasteboard, NSPasteboardTypeString, NSSwitch, NSView,
};
use objc2_foundation::{NSRect, NSString};

use super::controls::rect;
use super::widgets::{Button, Kind};
use super::COPY_TAG;
use crate::desktop::macos::{localization, ns, Controller};

pub(in crate::desktop::macos) use conversations::rows::{
    key_at, still_current, Counts, GrantKey, Kind as GrantKind, Scope,
};

pub(in crate::desktop::macos) struct CopiedButton {
    button: Retained<NSButton>,
    title: Retained<NSString>,
    at: std::time::Instant,
}

impl Controller {
    pub(in crate::desktop::macos) fn restore_copy_button(&self, force: bool) {
        let mut last = self.ivars().copied.borrow_mut();
        if let Some(copy) = last.take_if(|copy| force || copy.at.elapsed().as_secs() >= 2) {
            copy.button.setTitle(&copy.title);
            copy.button.setEnabled(true);
        }
    }

    /// A light button that copies `value` and shows it as its title.
    fn command(&self, view: &NSView, value: &str, frame: NSRect) -> Retained<Button> {
        let button = Button::new(
            self.mtm(),
            Kind::Link,
            value,
            Some("doc.on.doc"),
            frame,
            self.target(),
            sel!(copyCommand:),
        );
        button.setTag(self.copy_tag(value));
        button.setToolTip(Some(&NSString::from_str(&format!(
            "{}: {value}",
            localization::tr("Copy command")
        ))));
        view.addSubview(&button);
        button
    }

    /// Copies the value the last render registered for this button. Values
    /// come only from the app's own renders: phone commands and the fixed
    /// notification example. The button reads "Copied" for two seconds.
    pub(in crate::desktop::macos) fn copy_command(&self, button: &NSButton) {
        let value = usize::try_from(button.tag() - COPY_TAG)
            .ok()
            .and_then(|i| self.ivars().ui.borrow().copies.get(i).cloned());
        let Some(value) = value else {
            return;
        };
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if board.setString_forType(&NSString::from_str(&value), unsafe {
            NSPasteboardTypeString
        }) {
            self.restore_copy_button(true);
            let title = button.title();
            button.setTitle(&ns("Copied"));
            *self.ivars().copied.borrow_mut() = Some(CopiedButton {
                button: button.retain(),
                title,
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
