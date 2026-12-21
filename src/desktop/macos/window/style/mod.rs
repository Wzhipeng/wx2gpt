//! The app's visual style: colors for the current appearance, the type
//! scale and corner radii. Widgets and pages read colors from here only.

mod palette;

pub use palette::{Palette, Rgb};

use objc2::rc::Retained;
use objc2_app_kit::{
    NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor, NSFont,
};
use objc2_foundation::NSArray;

/// Corner radii: controls, rows and chips, then grouped surfaces.
pub const CONTROL_RADIUS: f64 = 9.;
pub const SURFACE_RADIUS: f64 = 12.;

thread_local! {
    static CURRENT: std::cell::Cell<Palette> = const { std::cell::Cell::new(Palette::new(false)) };
}

/// Set at the start of each render from the window's appearance. Labels
/// read it; custom views resolve their own colors while drawing.
pub fn set_current(p: Palette) {
    CURRENT.with(|c| c.set(p));
}

pub fn current() -> Palette {
    CURRENT.with(std::cell::Cell::get)
}

pub fn color(c: Rgb) -> Retained<NSColor> {
    alpha(c, 1.)
}

pub fn alpha(c: Rgb, a: f64) -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(
        f64::from(c.0) / 255.,
        f64::from(c.1) / 255.,
        f64::from(c.2) / 255.,
        a,
    )
}

/// True when `appearance` resolves to a dark one.
pub fn is_dark(appearance: &NSAppearance) -> bool {
    let names = unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
    appearance
        .bestMatchFromAppearancesWithNames(&names)
        .is_some_and(|name| &*name == unsafe { NSAppearanceNameDarkAqua })
}

pub fn palette_for(appearance: &NSAppearance) -> Palette {
    Palette::new(is_dark(appearance))
}

/// The type scale. The system font falls back to PingFang for Chinese.
pub enum Type {
    /// Page titles.
    Title,
    /// Group headings above a surface.
    Heading,
    /// Row and card names.
    Name,
    Body,
    /// Metadata, column headers and hints.
    Caption,
}

impl Type {
    pub fn font(&self) -> Retained<NSFont> {
        match self {
            Type::Title => NSFont::systemFontOfSize_weight(24., 0.4),
            Type::Heading => NSFont::systemFontOfSize_weight(13., 0.4),
            Type::Name => NSFont::systemFontOfSize_weight(14., 0.3),
            Type::Body => NSFont::systemFontOfSize(13.),
            Type::Caption => NSFont::systemFontOfSize(12.),
        }
    }

    /// A line height that fits the font, for single-line frames.
    pub fn line(&self) -> f64 {
        match self {
            Type::Title => 32.,
            Type::Heading | Type::Body => 18.,
            Type::Name => 20.,
            Type::Caption => 16.,
        }
    }
}
