//! Main window: a resizable sidebar layout for conversations, Dot, settings
//! and the guide. Closing only hides it; the app keeps running in the menu
//! bar and the Dock until Quit.
//!
//! Rendering uses a cached snapshot of the last refresh, so a resize or zoom
//! only recomputes frames and never reads settings or the login item again.
mod controls;
pub(super) mod layout;
mod pages;
mod sidebar;
use controls::*;
pub(super) use controls::{caption, rect, text};
pub(super) use pages::CopiedButton;

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType, NSButton, NSColor, NSControlSize,
    NSScreen, NSScrollView, NSScroller, NSScrollerStyle, NSView, NSWindow, NSWindowStyleMask,
    NSWindowTabbingMode,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use super::{app::readiness::Status, ns, tr, Controller};
use crate::desktop::Profile;
use layout::{Frame, Layout};

const AUTOSAVE: &str = "wx2gpt.main";

pub(super) const PAGE_CONVERSATIONS: isize = 0;
pub(super) const PAGE_DOT: isize = 1;
pub(super) const PAGE_SETTINGS: isize = 2;
pub(super) const PAGE_GUIDE: isize = 3;

/// Everything a render needs that would otherwise cost I/O.
#[derive(Clone)]
pub(super) struct Snapshot {
    pub meta: Profile,
    pub status: String,
    pub login: bool,
    pub running: bool,
    pub unavailable: bool,
}

pub(super) fn frame(f: Frame) -> NSRect {
    rect(f.x, f.y, f.w, f.h)
}

fn to_frame(r: NSRect) -> Frame {
    Frame::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

impl Controller {
    fn create_window(&self) -> Retained<NSWindow> {
        let mtm = self.mtm();
        let (w, h) = layout::DEFAULT_SIZE;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                rect(0., 0., w, h),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("wx2gpt"));
        window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
        window.setContentMinSize(NSSize::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1));
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        let name = NSString::from_str(AUTOSAVE);
        if !window.setFrameUsingName(&name) {
            window.center();
        }
        window.setFrameAutosaveName(&name);
        self.keep_onscreen(&window);
        let root = NSView::initWithFrame(mtm.alloc(), rect(0., 0., w, h));
        root.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        window.setContentView(Some(&root));
        window.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(self)));
        window
    }

    /// A saved frame from a display that is gone or smaller now.
    fn keep_onscreen(&self, window: &NSWindow) {
        let screens: Vec<Frame> = NSScreen::screens(self.mtm())
            .iter()
            .map(|s| to_frame(s.visibleFrame()))
            .collect();
        let now = to_frame(window.frame());
        let fitted = layout::fit_onscreen(now, &screens);
        if fitted != now {
            window.setFrame_display(frame(fitted), false);
        }
    }

    pub(super) fn show_window(&self) {
        if self.ivars().in_modal.get() {
            return;
        }
        if self.ivars().window.borrow().is_none() {
            let window = self.create_window();
            *self.ivars().window.borrow_mut() = Some(window);
        }
        self.refresh_menu(true);
        let window = self.ivars().window.borrow().clone();
        if let Some(window) = window {
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
        }
        let pair = self.ivars().pair_window.borrow().clone();
        if let Some(pair) = pair {
            pair.makeKeyAndOrderFront(None);
        }
        #[allow(deprecated)]
        NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
    }

    /// Opens a page in the window, e.g. Settings from the menu.
    pub(super) fn show_page(&self, page: isize) {
        self.select_page(page);
        self.show_window();
    }

    pub(super) fn select_page(&self, page: isize) {
        if self.ivars().page.get() != page {
            self.ivars().page.set(page);
            self.ivars().scroll_top.set(0.);
            *self.ivars().scroll.borrow_mut() = None;
        }
    }

    /// Called from the menu refresh with freshly loaded values.
    pub(super) fn refresh_window(&self, snapshot: Snapshot) {
        *self.ivars().snapshot.borrow_mut() = Some(snapshot);
        self.render();
    }

    /// Re-lays out the window from the cached snapshot after a resize.
    pub(super) fn relayout(&self) {
        let Some(window) = self.ivars().window.borrow().clone() else {
            return;
        };
        let Some(root) = window.contentView() else {
            return;
        };
        let size = root.frame().size;
        if self.ivars().drawn.get() != (size.width, size.height) {
            self.render();
        }
    }

    fn remember_scroll(&self) {
        let scroll = self.ivars().scroll.borrow_mut().take();
        if let Some(scroll) = scroll {
            if let Some(doc) = scroll.documentView() {
                let visible = scroll.documentVisibleRect();
                let from_top = doc.frame().size.height - (visible.origin.y + visible.size.height);
                self.ivars().scroll_top.set(from_top.max(0.));
            }
        }
    }

    fn render(&self) {
        let Some(window) = self.ivars().window.borrow().clone() else {
            return;
        };
        let Some(root) = window.contentView() else {
            return;
        };
        let Some(s) = self.ivars().snapshot.borrow().clone() else {
            return;
        };
        self.remember_scroll();
        let size = root.frame().size;
        self.ivars().drawn.set((size.width, size.height));
        let l = layout::layout(size.width, size.height);
        let view = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., l.width, l.height));
        self.sidebar(&view, &l, &s);
        if s.unavailable {
            self.problem(
                &view,
                &l,
                tr("Settings unavailable. Check desktop.json and its permissions."),
            );
        } else {
            let paired = s.meta.binding.is_some();
            match self.ivars().page.get() {
                PAGE_SETTINGS => self.settings_page(&view, &l, &s.meta, s.login, s.running),
                PAGE_DOT => self.dot_page(&view, &l, &s.meta, s.running),
                PAGE_GUIDE => self.guide_page(&view, &l, &s.meta),
                _ if !paired => self.welcome(&view, &l),
                _ => self.conversations_page(&view, &l, &s.meta, &s.status),
            }
        }
        footnote(
            &view,
            tr("Closing this window keeps wx2gpt running. Choose Quit (⌘Q) to stop it."),
            frame(l.footer),
        );
        root.setSubviews(&NSArray::from_retained_slice(&[view]));
    }

    /// Page title, one hint and right-aligned actions. Returns the buttons in
    /// the order given (the first is rightmost).
    fn header(
        &self,
        view: &NSView,
        l: &Layout,
        title: &str,
        hint: &str,
        actions: &[(&str, Sel, bool, f64)],
    ) -> Vec<Retained<NSButton>> {
        let h = l.header;
        let mut right = h.right();
        let mut buttons = Vec::new();
        for (label, action, enabled, width) in actions {
            right -= width;
            buttons.push(self.button(
                view,
                label,
                *action,
                rect(right, h.top() - 36., *width, 32.),
                *enabled,
            ));
            right -= 8.;
        }
        text(
            view,
            title,
            rect(h.x, h.top() - 34., (right - h.x).max(80.), 28.),
            20.,
            0.36,
        );
        paragraph(view, hint, rect(h.x, h.y, h.w, 42.));
        buttons
    }

    /// A card with a vertical scroll list; returns the document view of
    /// height `doc_h` (at least the visible height). The scroll offset from
    /// the top survives re-renders of the same page.
    fn scroll_list(&self, view: &NSView, area: Frame, doc_h: f64) -> (Retained<NSView>, f64) {
        card(view, frame(area));
        let inner = area.inset(2., 4.);
        let scroll = NSScrollView::initWithFrame(self.mtm().alloc(), frame(inner));
        scroll.setHasVerticalScroller(true);
        scroll.setHasHorizontalScroller(false);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        // With "always show scroll bars" a legacy scroller takes space on the
        // right. Reserve it so switches and buttons are never cut off, and
        // keep the document exactly as wide as what remains.
        let gutter = if scroll.scrollerStyle() == NSScrollerStyle::Legacy {
            NSScroller::scrollerWidthForControlSize_scrollerStyle(
                NSControlSize::Regular,
                NSScrollerStyle::Legacy,
                self.mtm(),
            )
        } else {
            0.
        };
        let width = (scroll.contentSize().width.min(inner.w) - gutter).max(0.);
        let doc_h = doc_h.max(inner.h);
        let doc = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., width, doc_h));
        scroll.setDocumentView(Some(&doc));
        let from_top = self.ivars().scroll_top.get().clamp(0., doc_h - inner.h);
        let clip = scroll.contentView();
        clip.scrollToPoint(NSPoint::new(0., doc_h - inner.h - from_top));
        scroll.reflectScrolledClipView(&clip);
        view.addSubview(&scroll);
        *self.ivars().scroll.borrow_mut() = Some(scroll);
        (doc, width)
    }

    fn problem(&self, view: &NSView, l: &Layout, reason: &str) {
        self.header(
            view,
            l,
            tr("Check this Mac"),
            reason,
            &[("Check again", objc2::sel!(checkCodex:), true, 140.)],
        );
        let b = l.body;
        card(view, rect(b.x, b.top() - 120., b.w, 120.));
        tile(
            view,
            "exclamationmark.triangle.fill",
            b.x + 18.,
            b.top() - 62.,
            &NSColor::systemOrangeColor(),
        );
        paragraph(
            view,
            tr("wx2gpt cannot read its settings in ~/.wx2gpt/desktop. Nothing is sent until this is fixed."),
            rect(b.x + 68., b.top() - 104., b.w - 88., 76.),
        );
    }

    fn welcome(&self, view: &NSView, l: &Layout) {
        let status = self.core().check.status;
        let ready = status == Status::Ready;
        let idle = self.core().pairing.is_none();
        self.header(
            view,
            l,
            tr("Welcome"),
            tr("Two steps: check Codex on this Mac, then scan with WeChat."),
            &[],
        );
        let b = l.body;
        let card_h = 212.;
        let top = b.top();
        card(view, rect(b.x, top - card_h, b.w, card_h));
        let accent = if ready {
            NSColor::systemGreenColor()
        } else {
            NSColor::systemOrangeColor()
        };
        let button_w = 150.;
        let text_w = b.w - 68. - button_w - 30.;
        // Step 1: Codex.
        tile(
            view,
            if ready {
                "checkmark.circle.fill"
            } else {
                "desktopcomputer"
            },
            b.x + 18.,
            top - 66.,
            &accent,
        );
        text(
            view,
            &format!("1  {}", tr(status.label())),
            rect(b.x + 68., top - 44., text_w, 22.),
            15.,
            0.28,
        );
        paragraph(
            view,
            tr(status.guidance()),
            rect(b.x + 68., top - 92., text_w, 46.),
        );
        self.button(
            view,
            "Check again",
            objc2::sel!(checkCodex:),
            rect(b.right() - button_w - 16., top - 62., button_w, 32.),
            status != Status::Checking,
        );
        rule(view, rect(b.x + 66., top - 106., b.w - 84., 1.));
        // Step 2: WeChat.
        tile(
            view,
            "qrcode.viewfinder",
            b.x + 18.,
            top - 166.,
            &NSColor::systemMintColor(),
        );
        text(
            view,
            &format!("2  {}", tr("Pair your own WeChat account")),
            rect(b.x + 68., top - 144., text_w, 22.),
            15.,
            0.28,
        );
        paragraph(
            view,
            tr("Scan with your phone. New conversations start with read-only access."),
            rect(b.x + 68., top - 192., text_w, 46.),
        );
        let pair = self.button(
            view,
            if idle { "Pair WeChat…" } else { "Pairing..." },
            objc2::sel!(pair:),
            rect(b.right() - button_w - 16., top - 162., button_w, 32.),
            idle && ready,
        );
        if idle && ready {
            pair.setKeyEquivalent(&ns("\r"));
        }
        let below = top - card_h - 14.;
        if crate::platform::private_fs::home_dir().is_ok_and(|dir| {
            dir.join(".openclaw/openclaw-weixin/accounts.json")
                .is_file()
        }) {
            self.button(
                view,
                "Use Existing Bot…",
                objc2::sel!(importBinding:),
                rect(b.x - 4., below - 32., 190., 32.),
                idle && ready,
            );
        } else {
            caption(
                view,
                tr("No OpenClaw required. Credentials stay in macOS Keychain."),
                rect(b.x, below - 22., b.w, 20.),
            );
        }
    }
}

fn footnote(view: &NSView, value: &str, area: NSRect) {
    symbol(
        view,
        "menubar.rectangle",
        rect(area.origin.x, area.origin.y + 2., 18., 18.),
        12.,
        &NSColor::secondaryLabelColor(),
    );
    caption(
        view,
        value,
        rect(
            area.origin.x + 24.,
            area.origin.y,
            area.size.width - 24.,
            20.,
        ),
    );
}
