//! Main window: a resizable sidebar layout for conversations, Dot, settings
//! and the guide. Closing only hides it; the app keeps running in the menu
//! bar and the Dock until Quit.
//!
//! Rendering uses a cached snapshot of the last refresh, so a resize or zoom
//! only recomputes frames and never reads settings again. Each render
//! replaces one content view; the Conversations search and scope live in a
//! separate toolbar view that is never rebuilt, so typing, input methods and
//! focus survive status refreshes.
mod controls;
pub(super) mod form_grid;
pub(super) mod layout;
mod pages;
mod sidebar;
pub(super) mod style;
mod toolbar;
pub(super) mod widgets;
use controls::*;
pub(super) use controls::{button_width, caption, rect};
pub(super) use pages::CopiedButton;
pub(super) use pages::{key_at, still_current, Counts, GrantKey, GrantKind, Scope};
pub(super) use toolbar::Toolbar;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSApplication, NSAutoresizingMaskOptions, NSBackingStoreType,
    NSControlSize, NSScreen, NSScrollView, NSScroller, NSScrollerStyle, NSView, NSWindow,
    NSWindowStyleMask, NSWindowTabbingMode, NSWindowTitleVisibility,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::{app::readiness::Status, localization::say, ns, tr, Controller};
use crate::desktop::Profile;
use layout::{Frame, Layout};
use style::{Palette, Type};
use widgets::{Fill, Kind, Role};

/// Where the window frame is saved. 0.9.4 uses a new name so a frame saved
/// by an earlier version is enlarged once to the screen-scaled size; the
/// older names, newest first, are only read, never changed.
const AUTOSAVE: &str = "wx2gpt.main.roomy";
const OLDER_AUTOSAVES: [&str; 2] = ["wx2gpt.main.spacious", "wx2gpt.main"];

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

/// Window state that outlives one render.
#[derive(Default)]
pub(super) struct Ui {
    /// The content view of the last render.
    content: Option<Retained<NSView>>,
    pub toolbar: Option<Toolbar>,
    /// The Conversations search text and scope.
    pub query: String,
    pub scope: Scope,
    /// Grant counts for the scope control, from the last Conversations render.
    pub counts: Counts,
    /// Values the copy buttons of the last render copy, by tag.
    pub copies: Vec<String>,
    /// Grants behind the revoke buttons of the last render, by tag.
    pub grants: Vec<GrantKey>,
    /// Whether the last render used the dark palette.
    pub dark: bool,
    /// Why the last settings switch did not take, shown on the Settings page.
    pub settings_note: Option<String>,
}

/// Tags of copy buttons start here; revoke buttons use the grant index.
pub(super) const COPY_TAG: isize = 5000;

pub(super) fn frame(f: Frame) -> NSRect {
    rect(f.x, f.y, f.w, f.h)
}

fn to_frame(r: NSRect) -> Frame {
    Frame::new(r.origin.x, r.origin.y, r.size.width, r.size.height)
}

impl Controller {
    fn create_window(&self) -> Retained<NSWindow> {
        let mtm = self.mtm();
        let (w, h) = layout::OPENING_FLOOR;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                rect(0., 0., w, h),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable
                    | NSWindowStyleMask::FullSizeContentView,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&NSString::from_str("wx2gpt"));
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        window.setContentMinSize(NSSize::new(layout::MIN_SIZE.0, layout::MIN_SIZE.1));
        window.setTabbingMode(NSWindowTabbingMode::Disallowed);
        self.start_frame(&window);
        // The content view starts at the real size, so the first render
        // lays out for it.
        let size = window.contentRectForFrameRect(window.frame()).size;
        let root = NSView::initWithFrame(mtm.alloc(), rect(0., 0., size.width, size.height));
        root.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        window.setContentView(Some(&root));
        window.setDelegate(Some(objc2::runtime::ProtocolObject::from_ref(self)));
        window
    }

    /// The saved frame, an older one enlarged once, or the opening size;
    /// then saved under this version's name and kept on a screen.
    fn start_frame(&self, window: &NSWindow) {
        let name = NSString::from_str(AUTOSAVE);
        let restore = |n: &NSString| {
            window
                .setFrameUsingName(n)
                .then(|| to_frame(window.frame()))
        };
        let saved = restore(&name);
        let older = match saved {
            Some(_) => None,
            None => OLDER_AUTOSAVES
                .iter()
                .find_map(|n| restore(&NSString::from_str(n))),
        };
        // The display the frame was restored to, if it still exists.
        let screen = window
            .screen()
            .or_else(|| NSScreen::mainScreen(self.mtm()))
            .map_or(Frame::new(0., 0., 1440., 900.), |s| {
                to_frame(s.visibleFrame())
            });
        let start = layout::start_frame(saved, older, screen);
        if Some(start) != saved {
            window.setFrame_display(frame(start), false);
        }
        window.setFrameAutosaveName(&name);
        self.keep_onscreen(window);
    }

    /// Saves the main window's final frame. Called once a resize ends, when
    /// the window is hidden and on quit, so an intermediate size from a
    /// live resize is never what reopens.
    pub(super) fn save_frame(&self) {
        if let Some(window) = self.ivars().window.borrow().as_ref() {
            window.saveFrameUsingName(&NSString::from_str(AUTOSAVE));
        }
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
            self.reset_scroll();
        }
    }

    /// The next render starts its list at the top.
    pub(super) fn reset_scroll(&self) {
        self.ivars().scroll_top.set(0.);
        *self.ivars().scroll.borrow_mut() = None;
    }

    /// The palette of the window's current appearance.
    fn appearance_palette(&self) -> Palette {
        match self.ivars().window.borrow().as_ref() {
            Some(w) => style::palette_for(&w.effectiveAppearance()),
            None => style::palette_for(
                &NSApplication::sharedApplication(self.mtm()).effectiveAppearance(),
            ),
        }
    }

    /// Re-renders after a switch between light and dark appearance, so
    /// labels pick up the new palette. Custom views redraw on their own.
    pub(super) fn follow_appearance(&self) {
        if self.appearance_palette().dark != self.ivars().ui.borrow().dark {
            self.render();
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
        let p = self.appearance_palette();
        style::set_current(p);
        self.remember_scroll();
        {
            let mut ui = self.ivars().ui.borrow_mut();
            ui.dark = p.dark;
            ui.copies.clear();
            ui.grants.clear();
        }
        let size = root.frame().size;
        self.ivars().drawn.set((size.width, size.height));
        let l = layout::layout(size.width, size.height);
        let view = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., l.width, l.height));
        widgets::surface(&view, rect(0., 0., l.width, l.height), Fill::Canvas, 0.);
        self.sidebar(&view, &l, &s);
        let page = self.ivars().page.get();
        let paired = s.meta.binding.is_some();
        let conversations = !s.unavailable && paired && page == PAGE_CONVERSATIONS;
        if s.unavailable {
            self.problem(
                &view,
                &l,
                tr("Settings unavailable. Check desktop.json and its permissions."),
            );
        } else {
            match page {
                PAGE_SETTINGS => self.settings_page(&view, &l, &s.meta, s.login, s.running),
                PAGE_DOT => self.dot_page(&view, &l, &s.meta, s.running),
                PAGE_GUIDE => self.guide_page(&view, &l, &s.meta),
                _ if !paired => self.welcome(&view, &l),
                _ => self.conversations_page(&view, &l, &s.meta, &s.status),
            }
        }
        footnote(
            &view,
            tr(if conversations {
                "Click a command to copy. Closing keeps the app running."
            } else {
                "Closing this window keeps wx2gpt running. Choose Quit (⌘Q) to stop it."
            }),
            frame(l.footer),
        );
        self.mount(&root, view);
        self.place_toolbar(&root, &l, conversations);
    }

    /// Swaps in the new content view below the persistent toolbar.
    fn mount(&self, root: &NSView, view: Retained<NSView>) {
        let old = self.ivars().ui.borrow_mut().content.replace(view.clone());
        match old {
            Some(old) if unsafe { old.superview() }.is_some() => {
                root.replaceSubview_with(&old, &view)
            }
            _ => root.addSubview_positioned_relativeTo(
                &view,
                objc2_app_kit::NSWindowOrderingMode::Below,
                None,
            ),
        }
    }

    /// Remembers a value for a copy button and returns its tag.
    pub(super) fn copy_tag(&self, value: &str) -> isize {
        let mut ui = self.ivars().ui.borrow_mut();
        ui.copies.push(value.to_owned());
        COPY_TAG + ui.copies.len() as isize - 1
    }

    /// Page title, one subtitle and right-aligned actions (the first is
    /// rightmost). Returns the buttons in the order given.
    fn header(
        &self,
        view: &NSView,
        l: &Layout,
        title: &str,
        subtitle: &str,
        actions: &[Action],
    ) -> Vec<Retained<widgets::Button>> {
        let h = l.header;
        let p = style::current();
        let mut right = h.right();
        let mut buttons = Vec::new();
        for a in actions {
            let width = button_width(a.title, a.symbol.is_some());
            right -= width;
            buttons.push(self.action_button(view, a, rect(right, h.top() - 38., width, 36.)));
            right -= 10.;
        }
        widgets::label(
            view,
            title,
            rect(
                h.x,
                h.top() - 36.,
                (right - h.x).max(80.),
                Type::Title.line(),
            ),
            Type::Title,
            p.text,
        );
        // Below the actions, so it can use the whole width and wrap once
        // in a narrow window instead of losing its end.
        widgets::wrapping(
            view,
            subtitle,
            rect(h.x, h.y - 12., h.w, 34.),
            Type::Body,
            p.body,
            2,
        );
        buttons
    }

    /// A vertical scroll view over `inner`. The scroll offset from the top
    /// survives re-renders of the same page.
    fn scroll_area(&self, view: &NSView, inner: Frame, doc_h: f64) -> (Retained<NSView>, f64) {
        let (scroll, width) = self.scroll_frame(inner);
        let doc = self.scroll_document(view, scroll, inner, width, doc_h);
        (doc, width)
    }

    /// The page's scroll view and the width its document may use, known
    /// before anything is measured.
    fn scroll_frame(&self, inner: Frame) -> (Retained<NSScrollView>, f64) {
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
        (scroll, width)
    }

    /// Puts a document of the given size into the scroll view, keeping the
    /// earlier scroll position.
    fn scroll_document(
        &self,
        view: &NSView,
        scroll: Retained<NSScrollView>,
        inner: Frame,
        width: f64,
        doc_h: f64,
    ) -> Retained<NSView> {
        let doc_h = doc_h.max(inner.h);
        let doc = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., width, doc_h));
        scroll.setDocumentView(Some(&doc));
        let from_top = self.ivars().scroll_top.get().clamp(0., doc_h - inner.h);
        let clip = scroll.contentView();
        clip.scrollToPoint(NSPoint::new(0., doc_h - inner.h - from_top));
        scroll.reflectScrolledClipView(&clip);
        view.addSubview(&scroll);
        *self.ivars().scroll.borrow_mut() = Some(scroll);
        doc
    }

    fn problem(&self, view: &NSView, l: &Layout, reason: &str) {
        self.header(
            view,
            l,
            tr("Check this Mac"),
            reason,
            &[Action {
                title: "Check again",
                symbol: Some("arrow.clockwise"),
                kind: Kind::Primary,
                action: objc2::sel!(checkCodex:),
                enabled: true,
            }],
        );
        let b = l.body;
        card(view, rect(b.x, b.top() - 112., b.w, 112.));
        tile(
            view,
            "exclamationmark.triangle.fill",
            b.x + 20.,
            b.top() - 58.,
            Role::Warning,
        );
        paragraph(
            view,
            tr("Cannot read settings in ~/.wx2gpt/desktop. Nothing is sent until fixed."),
            rect(b.x + 72., b.top() - 96., b.w - 92., 72.),
        );
    }

    /// Before pairing: two numbered steps on one surface, the next one
    /// carrying the page's only primary action. The subtitle says which
    /// step is next. In a narrow window each button moves below its text,
    /// so the steps wrap instead of being cut.
    fn welcome(&self, view: &NSView, l: &Layout) {
        let status = self.core().check.status;
        let ready = status == Status::Ready;
        let idle = self.core().pairing.is_none();
        let p = style::current();
        let subtitle = match status {
            Status::Ready => say(
                "Codex is ready. Pair your WeChat next.",
                "Codex 已就绪，请绑定微信。",
            ),
            Status::Checking => say(
                "Checking Codex on this Mac…",
                "正在检查这台 Mac 上的 Codex…",
            ),
            _ => say(
                "First get Codex ready on this Mac, then pair WeChat.",
                "请先让这台 Mac 上的 Codex 就绪，再绑定微信。",
            ),
        };
        self.header(view, l, tr("Welcome"), subtitle, &[]);
        let b = l.body;
        let button_w = 156.;
        let narrow = b.w < 600.;
        let text_x = b.x + 72.;
        let text_w = if narrow {
            b.w - 92.
        } else {
            b.w - 72. - button_w - 36.
        };
        let codex_hint = if ready {
            say(
                "Signed in. Nothing is shared yet.",
                "已登录，尚未共享任何内容。",
            )
        } else {
            tr(status.guidance())
        };
        struct Step<'a> {
            icon: &'static str,
            role: Role,
            title: String,
            hint: &'a str,
            button: (Kind, &'static str, &'static str, objc2::runtime::Sel, bool),
        }
        let steps = [
            Step {
                icon: if ready {
                    "checkmark.circle.fill"
                } else {
                    "desktopcomputer"
                },
                role: if ready { Role::Accent } else { Role::Warning },
                title: format!("1  {}", tr(status.label())),
                hint: codex_hint,
                button: (
                    if ready {
                        Kind::Secondary
                    } else {
                        Kind::Primary
                    },
                    "Check again",
                    "arrow.clockwise",
                    objc2::sel!(checkCodex:),
                    status != Status::Checking,
                ),
            },
            Step {
                icon: "qrcode.viewfinder",
                role: Role::Accent,
                title: format!("2  {}", tr("Pair your own WeChat account")),
                hint: tr("Scan with your phone, then choose the default chat permission."),
                button: (
                    if ready {
                        Kind::Primary
                    } else {
                        Kind::Secondary
                    },
                    if idle { "Pair WeChat…" } else { "Pairing..." },
                    "qrcode",
                    objc2::sel!(pair:),
                    idle && ready,
                ),
            },
        ];
        let mtm = self.mtm();
        let heights: Vec<f64> = steps
            .iter()
            .map(|s| {
                let hint = text_height(mtm, s.hint, Type::Body, text_w).max(18.);
                let below = if narrow { 14. + 36. } else { 0. };
                (24. + 6. + hint + below).max(if narrow { 0. } else { 56. })
            })
            .collect();
        let card_h = 26. + heights.iter().sum::<f64>() + 28. * (steps.len() - 1) as f64 + 24.;
        let top = b.top();
        card(view, rect(b.x, top - card_h, b.w, card_h));
        let mut y = top - 26.;
        for (i, (step, h)) in steps.iter().zip(&heights).enumerate() {
            if i > 0 {
                y -= 14.;
                rule(view, rect(text_x, y, b.w - 92., 1.));
                y -= 14.;
            }
            tile(view, step.icon, b.x + 20., y - 38., step.role);
            widgets::label(
                view,
                &step.title,
                rect(text_x, y - 22., text_w, 22.),
                Type::Name,
                p.text,
            );
            let hint_h = text_height(mtm, step.hint, Type::Body, text_w).max(18.);
            widgets::wrapping(
                view,
                step.hint,
                rect(text_x, y - 28. - hint_h, text_w, hint_h),
                Type::Body,
                p.body,
                0,
            );
            let (kind, title, symbol, action, enabled) = step.button;
            let frame = if narrow {
                rect(text_x, y - h, button_w, 36.)
            } else {
                rect(b.right() - button_w - 20., y - 40., button_w, 36.)
            };
            let button =
                self.styled_button(view, kind, title, Some(symbol), action, frame, enabled);
            if kind == Kind::Primary && enabled && action == objc2::sel!(pair:) {
                button.setKeyEquivalent(&ns("\r"));
            }
            y -= h;
        }
        let below = top - card_h - 16.;
        if crate::platform::private_fs::home_dir().is_ok_and(|dir| {
            dir.join(".openclaw/openclaw-weixin/accounts.json")
                .is_file()
        }) {
            self.styled_button(
                view,
                Kind::Link,
                "Use Existing Bot…",
                Some("arrow.triangle.branch"),
                objc2::sel!(importBinding:),
                rect(b.x, below - 34., 200., 34.),
                idle && ready,
            );
        } else {
            let text = tr("No OpenClaw required. Credentials stay in macOS Keychain.");
            let h = text_height(mtm, text, Type::Caption, b.w).max(16.);
            widgets::wrapping(
                view,
                text,
                rect(b.x, below - h, b.w, h),
                Type::Caption,
                p.body,
                0,
            );
        }
    }
}

/// One line of help at the bottom of a page, after an info glyph.
fn footnote(view: &NSView, value: &str, area: NSRect) {
    // The glyph centred on the text's capitals, not on the label's frame.
    let middle = area.origin.y + 20. - widgets::cap_middle(Type::Caption);
    symbol(
        view,
        "info.circle",
        rect(area.origin.x, middle - 8., 16., 16.),
        12.,
        &style::color(style::current().body),
    );
    caption(
        view,
        value,
        rect(
            area.origin.x + 22.,
            area.origin.y,
            area.size.width - 22.,
            20.,
        ),
    );
}
