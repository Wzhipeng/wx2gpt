//! Left sidebar: brand, connection status (icon shape plus text, never color
//! alone), Start/Stop, page navigation, language and version.

use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSButton, NSCellImagePosition, NSColor, NSFont, NSImage,
    NSImageView, NSTextAlignment, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial,
    NSVisualEffectView,
};
use objc2_foundation::NSString;

use super::controls::{background, caption, rect, rule, symbol, text};
use super::layout::Layout;
use super::{Snapshot, PAGE_CONVERSATIONS, PAGE_DOT, PAGE_GUIDE, PAGE_SETTINGS};
use crate::desktop::macos::{localization, ns, tr, Controller};

const PAGES: [(isize, &str, &str); 4] = [
    (
        PAGE_CONVERSATIONS,
        "Conversations",
        "bubble.left.and.bubble.right",
    ),
    (PAGE_DOT, "Dot", "circle.dotted.circle"),
    (PAGE_SETTINGS, "Settings", "gearshape"),
    (PAGE_GUIDE, "Guide", "book"),
];

/// Icon and tint for a status label. The icon shape differs per state.
pub(in crate::desktop::macos) fn status_look(
    status: &str,
) -> (&'static str, objc2::rc::Retained<NSColor>) {
    match status {
        "Online" => ("checkmark.circle.fill", NSColor::systemGreenColor()),
        "Not paired" => ("qrcode", NSColor::secondaryLabelColor()),
        "Stopped" => ("pause.circle", NSColor::secondaryLabelColor()),
        "Starting..." | "Waiting for Keychain" => ("clock", NSColor::systemOrangeColor()),
        _ => (
            "exclamationmark.triangle.fill",
            NSColor::systemOrangeColor(),
        ),
    }
}

impl Controller {
    pub(super) fn sidebar(&self, view: &NSView, l: &Layout, s: &Snapshot) {
        let mtm = self.mtm();
        let side = l.sidebar;
        let effect = NSVisualEffectView::initWithFrame(mtm.alloc(), super::frame(side));
        effect.setMaterial(NSVisualEffectMaterial::Sidebar);
        effect.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        view.addSubview(&effect);
        rule(view, rect(side.right() - 1., 0., 1., side.h));
        let pad = 14.;
        let inner = side.w - 2. * pad;
        let mut y = side.top() - 18.;

        // Brand.
        let icon = NSImageView::new(mtm);
        icon.setFrame(rect(pad - 2., y - 30., 30., 30.));
        icon.setImage(
            NSApplication::sharedApplication(mtm)
                .applicationIconImage()
                .as_deref(),
        );
        view.addSubview(&icon);
        text(
            view,
            "wx2gpt",
            rect(pad + 34., y - 26., inner - 34., 22.),
            16.,
            0.4,
        );
        y -= 52.;

        // Status: icon shape and text.
        let (name, tint) = status_look(&s.status);
        symbol(view, name, rect(pad, y - 18., 16., 18.), 12., &tint);
        let label = status_label(
            view,
            tr(&s.status),
            rect(pad + 22., y - 34., inner - 22., 34.),
        );
        label.setAccessibilityLabel(Some(&NSString::from_str(&format!(
            "{} {}",
            tr("Status"),
            tr(&s.status)
        ))));
        y -= 46.;

        // Start / Stop.
        if s.meta.binding.is_some() {
            let (title, action) = if s.running {
                ("Stop", sel!(stopWorker:))
            } else {
                ("Start", sel!(startWorker:))
            };
            let button = self.button(
                view,
                title,
                action,
                rect(pad - 4., y - 32., inner + 8., 32.),
                true,
            );
            if !s.running {
                button.setKeyEquivalent(&ns("\r"));
            }
            y -= 46.;
        }
        rule(view, rect(pad, y, inner, 1.));
        y -= 10.;

        // Navigation.
        let current = self.ivars().page.get();
        for (page, title, icon) in PAGES {
            y -= 30.;
            let selected = page == current;
            let row = rect(pad - 6., y, inner + 12., 28.);
            if selected {
                background(
                    view,
                    row,
                    7.,
                    &NSColor::controlAccentColor().colorWithAlphaComponent(0.18),
                );
            }
            let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(icon),
                None,
            );
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &ns(title),
                    Some(self.target()),
                    Some(sel!(changePage:)),
                    mtm,
                )
            };
            if let Some(image) = image {
                button.setImage(Some(&image));
                button.setImagePosition(NSCellImagePosition::ImageLeading);
            }
            button.setBordered(false);
            button.setAlignment(NSTextAlignment::Left);
            button.setTag(page);
            button.setFont(Some(&NSFont::systemFontOfSize_weight(
                13.,
                if selected { 0.3 } else { 0. },
            )));
            button.setContentTintColor(Some(&*if selected {
                NSColor::controlAccentColor()
            } else {
                NSColor::labelColor()
            }));
            button.setFrame(rect(pad - 2., y + 2., inner + 4., 24.));
            button.setAccessibilitySelected(selected);
            view.addSubview(&button);
            y -= 2.;
        }

        // Language and version at the bottom.
        let lang = self.button(
            view,
            localization::switch_title(),
            sel!(toggleLanguage:),
            rect(pad - 4., 36., inner + 8., 28.),
            self.core().pairing.is_none(),
        );
        if let Some(globe) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
            &NSString::from_str("globe"),
            None,
        ) {
            lang.setImage(Some(&globe));
            lang.setImagePosition(NSCellImagePosition::ImageLeading);
        }
        lang.setToolTip(Some(&ns("Interface language")));
        caption(
            view,
            concat!("v", env!("CARGO_PKG_VERSION")),
            rect(pad, 12., inner, 18.),
        );
    }
}

/// A small wrapping secondary label (up to two lines).
fn status_label(
    view: &NSView,
    value: &str,
    frame: objc2_foundation::NSRect,
) -> objc2::rc::Retained<objc2_app_kit::NSTextField> {
    let field =
        objc2_app_kit::NSTextField::wrappingLabelWithString(&NSString::from_str(value), view.mtm());
    field.setFrame(frame);
    field.setFont(Some(&NSFont::systemFontOfSize(12.)));
    field.setTextColor(Some(&NSColor::secondaryLabelColor()));
    field.setMaximumNumberOfLines(2);
    view.addSubview(&field);
    field
}
