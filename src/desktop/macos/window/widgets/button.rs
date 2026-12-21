//! The app's button: a real `NSButton` (keyboard, accessibility, key
//! equivalents and default-button behavior stay native) that draws its own
//! rounded fill, icon and title, with hover, pressed, focus and disabled
//! states and a pointing-hand cursor.

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSAttributedStringNSStringDrawing, NSButton, NSCursor, NSEvent,
    NSFont, NSTrackingArea, NSTrackingAreaOptions, NSView,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::draw;
use crate::desktop::macos::window::style::{self, Palette, Rgb, CONTROL_RADIUS};

/// What a button is for. There is at most one `Primary` per area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The one filled jade action of an area.
    Primary,
    /// A bordered white action next to a primary one.
    Secondary,
    /// Jade text without a fill: copy and other light actions.
    Link,
    /// A muted icon that turns red on hover: revoke.
    Remove,
    /// The bright connect action on the dark sidebar.
    Connect,
    /// A quieter action on the dark sidebar: stop.
    OnDark,
    /// A sidebar page; `true` when it is the current one.
    Nav(bool),
    /// A bordered action that removes something: forget pairing.
    Danger,
    /// The filled red confirmation of a removal in a sheet.
    Destructive,
    /// A settings value that opens an editor: text, then a chevron.
    Value,
}

pub struct Ivars {
    kind: Cell<Kind>,
    symbol: RefCell<Option<&'static str>>,
    hover: Cell<bool>,
    tracking: RefCell<Option<Retained<NSTrackingArea>>>,
}

/// Fill, border and content colors for one state.
struct Look {
    fill: Option<(Rgb, f64)>,
    border: Option<Rgb>,
    content: Rgb,
}

fn look(kind: Kind, p: &Palette, hover: bool, pressed: bool) -> Look {
    let wash = |base: Rgb| {
        if pressed {
            Some((base, 1.))
        } else if hover {
            Some((base, 0.7))
        } else {
            None
        }
    };
    match kind {
        Kind::Primary => Look {
            fill: Some((
                if pressed {
                    p.action_pressed
                } else if hover {
                    p.action_hover
                } else {
                    p.action
                },
                1.,
            )),
            border: None,
            content: p.on_action,
        },
        Kind::Secondary => Look {
            fill: Some((
                if pressed {
                    p.border
                } else if hover {
                    p.chip
                } else {
                    p.surface
                },
                1.,
            )),
            border: Some(p.border),
            content: p.text,
        },
        Kind::Link => Look {
            fill: wash(p.tint),
            border: None,
            content: p.accent,
        },
        Kind::Remove => Look {
            fill: wash(p.chip),
            border: None,
            content: if hover || pressed { p.danger } else { p.body },
        },
        Kind::Connect => Look {
            fill: Some((
                p.sidebar_accent,
                if pressed {
                    0.78
                } else if hover {
                    0.9
                } else {
                    1.
                },
            )),
            border: None,
            content: p.on_sidebar_accent,
        },
        Kind::Danger => Look {
            fill: Some((
                if pressed {
                    p.border
                } else if hover {
                    p.chip
                } else {
                    p.surface
                },
                1.,
            )),
            border: Some(p.border),
            content: p.danger,
        },
        Kind::Destructive => Look {
            fill: Some((
                if pressed {
                    p.destructive_pressed
                } else if hover {
                    p.destructive_hover
                } else {
                    p.destructive
                },
                1.,
            )),
            border: None,
            content: p.on_action,
        },
        Kind::Value => Look {
            fill: wash(p.tint),
            border: None,
            content: p.accent,
        },
        Kind::OnDark => Look {
            fill: Some((
                p.sidebar_selected,
                if pressed {
                    1.
                } else if hover {
                    0.85
                } else {
                    0.6
                },
            )),
            border: None,
            content: p.sidebar_text,
        },
        Kind::Nav(selected) => Look {
            fill: if selected {
                Some((p.sidebar_selected, 1.))
            } else if hover || pressed {
                Some((p.sidebar_panel, 1.))
            } else {
                None
            },
            border: None,
            content: p.sidebar_text,
        },
    }
}

define_class!(
    #[unsafe(super(
        NSButton,
        objc2_app_kit::NSControl,
        NSView,
        objc2_app_kit::NSResponder,
        objc2_foundation::NSObject
    ))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTButton"]
    #[ivars = Ivars]
    pub struct Button;

    impl Button {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            self.paint();
        }

        #[unsafe(method(updateTrackingAreas))]
        fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking.borrow_mut().take() {
                self.removeTrackingArea(&old);
            }
            let area = unsafe {
                NSTrackingArea::initWithRect_options_owner_userInfo(
                    self.mtm().alloc(),
                    self.bounds(),
                    NSTrackingAreaOptions::MouseEnteredAndExited
                        | NSTrackingAreaOptions::ActiveInActiveApp
                        | NSTrackingAreaOptions::InVisibleRect,
                    Some(self.as_ref()),
                    None,
                )
            };
            self.addTrackingArea(&area);
            *self.ivars().tracking.borrow_mut() = Some(area);
            unsafe { msg_send![super(self), updateTrackingAreas] }
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: &NSEvent) {
            self.ivars().hover.set(true);
            self.redraw();
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: &NSEvent) {
            self.ivars().hover.set(false);
            self.redraw();
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            if self.isEnabled() {
                self.addCursorRect_cursor(self.bounds(), &NSCursor::pointingHandCursor());
            }
        }

        #[unsafe(method(setEnabled:))]
        fn set_enabled(&self, enabled: bool) {
            unsafe { msg_send![super(self), setEnabled: enabled] }
            if let Some(window) = self.window() {
                window.invalidateCursorRectsForView(self);
            }
            self.redraw();
        }

        #[unsafe(method(drawFocusRingMask))]
        fn draw_focus_ring_mask(&self) {
            draw::rounded(self.bounds(), CONTROL_RADIUS).fill();
        }

        #[unsafe(method(focusRingMaskBounds))]
        fn focus_ring_mask_bounds(&self) -> NSRect {
            self.bounds()
        }
    }
);

impl Button {
    pub fn new(
        mtm: MainThreadMarker,
        kind: Kind,
        title: &str,
        symbol: Option<&'static str>,
        frame: NSRect,
        target: &AnyObject,
        action: Sel,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            kind: Cell::new(kind),
            symbol: RefCell::new(symbol),
            hover: Cell::new(false),
            tracking: RefCell::new(None),
        });
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        this.setTitle(&NSString::from_str(title));
        this.setBordered(false);
        unsafe {
            this.setTarget(Some(target));
            this.setAction(Some(action));
        }
        this
    }

    /// Swaps the icon, for a disclosure that opens and closes.
    pub fn set_symbol(&self, symbol: Option<&'static str>) {
        *self.ivars().symbol.borrow_mut() = symbol;
        self.redraw();
    }

    /// The width the title and icon need, without padding.
    pub fn content_width(&self) -> f64 {
        let title = self.title().to_string();
        let font = NSFont::systemFontOfSize_weight(13., 0.3);
        let black = style::color(Rgb(0, 0, 0));
        let text = (!title.is_empty()).then(|| draw::styled(&title, &font, &black).size().width);
        let icon = self.ivars().symbol.borrow().map(|_| 21.);
        text.unwrap_or(0.) + icon.unwrap_or(0.)
    }

    fn redraw(&self) {
        let view: &NSView = self;
        view.setNeedsDisplay(true);
    }

    fn paint(&self) {
        let p = style::palette_for(&self.effectiveAppearance());
        let kind = self.ivars().kind.get();
        let enabled = self.isEnabled();
        let hover = enabled && self.ivars().hover.get();
        let pressed = enabled && self.isHighlighted();
        let look = look(kind, &p, hover, pressed);
        let fade = if enabled { 1. } else { 0.45 };
        let frame = self.bounds();
        if let Some((fill, a)) = look.fill {
            draw::fill(frame, CONTROL_RADIUS, &style::alpha(fill, a * fade));
        }
        if let Some(border) = look.border {
            draw::stroke(frame, CONTROL_RADIUS, &style::alpha(border, fade));
        }
        let content = style::alpha(look.content, fade);
        let title = self.title().to_string();
        let selected = matches!(kind, Kind::Nav(true));
        let font = NSFont::systemFontOfSize_weight(
            13.,
            if selected || !matches!(kind, Kind::Nav(_)) {
                0.3
            } else {
                0.1
            },
        );
        let text = (!title.is_empty()).then(|| draw::styled(&title, &font, &content));
        let icon_color = if selected {
            style::color(p.sidebar_accent)
        } else {
            content.clone()
        };
        let icon = self
            .ivars()
            .symbol
            .borrow()
            .and_then(|name| draw::symbol(name, 13., &icon_color));
        let icon_w = icon.as_ref().map_or(0., |i| i.size().width);
        let text_w = text.as_ref().map_or(0., |t| t.size().width);
        let gap = if icon.is_some() && text.is_some() {
            8.
        } else {
            0.
        };
        let x = match kind {
            Kind::Nav(_) => 12.,
            // Right-aligned: the value, then the chevron.
            Kind::Value => (frame.size.width - 10. - icon_w - gap - text_w).max(6.),
            _ => ((frame.size.width - icon_w - gap - text_w) / 2.)
                .max(8.)
                .round(),
        };
        let mid = frame.size.height / 2.;
        let line = NSRect::new(
            NSPoint::new(0., 0.),
            NSSize::new(frame.size.width, frame.size.height),
        );
        let (icon_x, text_x) = if kind == Kind::Value {
            (x + text_w + gap, x)
        } else {
            (x, x + icon_w + gap)
        };
        if let Some(icon) = &icon {
            draw::symbol_at(icon, icon_x + icon_w / 2., mid);
        }
        if let Some(text) = &text {
            draw::text_at(text, text_x, line);
        }
    }
}
