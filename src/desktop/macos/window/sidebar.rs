//! Left sidebar on ink navy in both appearances: brand, a status panel with
//! the one connect action, page navigation, then language and version.
//! Status is shown by icon shape and text, never by color alone.

use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSApplication, NSImageView, NSView};
use objc2_foundation::NSString;

use super::controls::{rect, symbol};
use super::layout::{Layout, SIDEBAR_MAX, TITLEBAR};
use super::style::{self, Palette, Rgb, Type};
use super::widgets::{self, surface, Button, Fill, Kind};
use super::{Snapshot, PAGE_CONVERSATIONS, PAGE_DOT, PAGE_GUIDE, PAGE_SETTINGS};
use crate::desktop::macos::{localization, ns, tr, Controller};

const PAGES: [(isize, &str, &str); 4] = [
    (
        PAGE_CONVERSATIONS,
        "Conversations",
        "bubble.left.and.bubble.right",
    ),
    (PAGE_DOT, "Dot", "circle.hexagongrid"),
    (PAGE_SETTINGS, "Settings", "slider.horizontal.3"),
    (PAGE_GUIDE, "Guide", "book"),
];

/// Icon and color for a status label. The icon shape differs per state.
fn status_look(status: &str, p: &Palette) -> (&'static str, Rgb) {
    match status {
        "Online" => ("checkmark.circle.fill", p.sidebar_accent),
        "Not paired" => ("qrcode", p.sidebar_body),
        "Stopped" => ("pause.circle", p.sidebar_body),
        "Starting..." | "Waiting for Keychain" => ("clock", Rgb::hex(0xF2B45A)),
        _ => ("exclamationmark.triangle.fill", Rgb::hex(0xF2B45A)),
    }
}

impl Controller {
    pub(super) fn sidebar(&self, view: &NSView, l: &Layout, s: &Snapshot) {
        let mtm = self.mtm();
        let p = style::current();
        let side = l.sidebar;
        surface(view, super::frame(side), Fill::Sidebar, 0.);
        let pad = 16.;
        let inner = side.w - 2. * pad;
        let mut y = side.top() - TITLEBAR - 6.;

        // Brand.
        let icon = NSImageView::new(mtm);
        icon.setFrame(rect(pad - 2., y - 32., 32., 32.));
        icon.setImage(
            NSApplication::sharedApplication(mtm)
                .applicationIconImage()
                .as_deref(),
        );
        view.addSubview(&icon);
        let brand = widgets::label(
            view,
            "wx2gpt",
            rect(pad + 38., y - 27., inner - 38., 22.),
            Type::Name,
            p.sidebar_text,
        );
        brand.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize_weight(
            18., 0.5,
        )));
        y -= 52.;

        // Status and the connect action.
        let action = self.sidebar_action(s);
        let panel_h = if action.is_some() { 96. } else { 50. };
        let panel = rect(pad - 6., y - panel_h, inner + 12., panel_h);
        surface(view, panel, Fill::SidebarPanel, 12.);
        let (name, tint) = status_look(&s.status, &p);
        let top = y - 14.;
        symbol(
            view,
            name,
            rect(pad + 4., top - 16., 14., 16.),
            11.,
            &style::color(tint),
        );
        let label = widgets::wrapping(
            view,
            tr(&s.status),
            rect(pad + 24., top - 34., inner - 28., 34.),
            Type::Caption,
            p.sidebar_text,
            2,
        );
        label.setFont(Some(&objc2_app_kit::NSFont::systemFontOfSize_weight(
            12.5, 0.23,
        )));
        label.setAccessibilityLabel(Some(&NSString::from_str(&format!(
            "{} {}",
            tr("Status"),
            tr(&s.status)
        ))));
        if let Some((kind, title, symbol, selector)) = action {
            let button = Button::new(
                mtm,
                kind,
                tr(title),
                Some(symbol),
                rect(pad + 4., y - panel_h + 12., inner - 8., 36.),
                self.target(),
                selector,
            );
            if kind == Kind::Connect {
                button.setKeyEquivalent(&ns("\r"));
            }
            view.addSubview(&button);
        }
        y -= panel_h + 22.;

        // Navigation.
        let current = self.ivars().page.get();
        // The narrow sidebar has no room for the long name of the first page.
        let compact = l.sidebar.w < SIDEBAR_MAX;
        for (page, title, icon) in PAGES {
            y -= 38.;
            let selected = page == current;
            let title = if compact && page == PAGE_CONVERSATIONS {
                "Chats"
            } else {
                title
            };
            let button = Button::new(
                mtm,
                Kind::Nav(selected),
                tr(title),
                Some(icon),
                rect(pad - 6., y, inner + 12., 36.),
                self.target(),
                sel!(changePage:),
            );
            button.setTag(page);
            button.setAccessibilitySelected(selected);
            view.addSubview(&button);
            y -= 4.;
        }

        // Language and version at the bottom.
        surface(view, rect(pad, 86., inner, 1.), Fill::SidebarPanel, 0.);
        let lang = Button::new(
            mtm,
            Kind::Nav(false),
            localization::switch_title(),
            Some("globe"),
            rect(pad - 6., 42., inner + 12., 34.),
            self.target(),
            sel!(toggleLanguage:),
        );
        lang.setEnabled(self.core().pairing.is_none());
        lang.setToolTip(Some(&ns("Interface language")));
        view.addSubview(&lang);
        widgets::label(
            view,
            concat!("v", env!("CARGO_PKG_VERSION")),
            rect(pad + 6., 14., inner - 6., 16.),
            Type::Caption,
            p.sidebar_body,
        );
    }

    /// The status panel's single action: connect or stop. Before pairing
    /// the welcome page owns the next step, so the panel only shows status.
    fn sidebar_action(
        &self,
        s: &Snapshot,
    ) -> Option<(Kind, &'static str, &'static str, objc2::runtime::Sel)> {
        s.meta.binding.as_ref()?;
        Some(if s.running {
            (Kind::OnDark, "Stop", "stop.circle", sel!(stopWorker:))
        } else {
            (Kind::Connect, "Start", "bolt.fill", sel!(startWorker:))
        })
    }
}
