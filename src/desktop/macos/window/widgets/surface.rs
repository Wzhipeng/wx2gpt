//! A rounded, filled view for pages, grouped settings, chips and tiles. It
//! resolves its colors at draw time, so it follows light and dark mode
//! without a re-render.

use std::cell::Cell;

use objc2::rc::Retained;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAppearanceCustomization, NSView};
use objc2_foundation::NSRect;

use super::draw;
use crate::desktop::macos::window::style::{self, Palette, Rgb};

/// What a surface is filled with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fill {
    Canvas,
    /// A white (or deep slate) grouped surface with a hairline border.
    Surface,
    /// The surface color without a border, for rows inside a surface.
    Plain,
    /// Pale jade with a jade border: the safe chat and selections.
    Tint,
    Chip,
    Sidebar,
    SidebarPanel,
    /// A soft wash of a color role, for icon tiles.
    Wash(Role, f64),
    /// A sheet callout: pale amber or red with a stronger border.
    Caution,
    Alarm,
}

/// Palette roles a wash can use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Accent,
    Body,
    Warning,
    Blue,
}

impl Role {
    pub fn rgb(self, p: &Palette) -> Rgb {
        match self {
            Role::Accent => p.accent,
            Role::Body => p.body,
            Role::Warning => p.warning,
            Role::Blue => {
                if p.dark {
                    Rgb::hex(0x8EB4FF)
                } else {
                    Rgb::hex(0x3B63C8)
                }
            }
        }
    }
}

pub struct Ivars {
    fill: Cell<Fill>,
    radius: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSView, objc2_app_kit::NSResponder, objc2_foundation::NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTSurface"]
    #[ivars = Ivars]
    pub struct Surface;

    impl Surface {
        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let p = style::palette_for(&self.effectiveAppearance());
            let frame = self.bounds();
            let radius = self.ivars().radius.get();
            let (fill, border) = match self.ivars().fill.get() {
                Fill::Canvas => (style::color(p.canvas), None),
                Fill::Surface => (style::color(p.surface), Some(p.border)),
                Fill::Plain => (style::color(p.surface), None),
                Fill::Tint => (style::color(p.tint), Some(blend(p.tint, p.accent))),
                Fill::Chip => (style::color(p.chip), None),
                Fill::Sidebar => (style::color(p.sidebar), None),
                Fill::SidebarPanel => (style::color(p.sidebar_panel), None),
                Fill::Wash(role, a) => (style::alpha(role.rgb(&p), a), None),
                Fill::Caution => (
                    style::color(p.warning_tint),
                    Some(blend(p.warning_tint, p.warning)),
                ),
                Fill::Alarm => (
                    style::color(p.danger_tint),
                    Some(blend(p.danger_tint, p.danger)),
                ),
            };
            draw::fill(frame, radius, &fill);
            if let Some(border) = border {
                draw::stroke(frame, radius, &style::color(border));
            }
        }
    }
);

/// A border between a tint and its accent, a little stronger than the fill.
fn blend(a: Rgb, b: Rgb) -> Rgb {
    let mix = |x: u8, y: u8| ((u16::from(x) * 3 + u16::from(y)) / 4) as u8;
    Rgb(mix(a.0, b.0), mix(a.1, b.1), mix(a.2, b.2))
}

impl Surface {
    pub fn new(mtm: MainThreadMarker, frame: NSRect, fill: Fill, radius: f64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            fill: Cell::new(fill),
            radius: Cell::new(radius),
        });
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

impl Surface {
    pub fn set_fill(&self, fill: Fill) {
        if self.ivars().fill.get() != fill {
            self.ivars().fill.set(fill);
            self.setNeedsDisplay(true);
        }
    }
}

/// Adds a surface to `view` and returns it, so content can go inside.
pub fn surface(view: &NSView, frame: NSRect, fill: Fill, radius: f64) -> Retained<Surface> {
    let s = Surface::new(view.mtm(), frame, fill, radius);
    view.addSubview(&s);
    s
}
