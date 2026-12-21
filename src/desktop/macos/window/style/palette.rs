//! The app's colors for light and dark appearance, as plain numbers so the
//! contrast of every text and control pair can be tested.
//!
//! The sidebar is ink navy in both appearances; pages sit on a cool tinted
//! canvas with white (or deep slate) grouped surfaces and jade actions.

/// An sRGB color, 0–255 per channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const fn hex(v: u32) -> Rgb {
        Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
    }

    /// Relative luminance (WCAG 2.x).
    #[cfg(test)]
    fn luminance(self) -> f64 {
        let lin = |c: u8| {
            let c = f64::from(c) / 255.;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(self.0) + 0.7152 * lin(self.1) + 0.0722 * lin(self.2)
    }

    /// WCAG contrast ratio between two colors, 1–21.
    #[cfg(test)]
    pub fn contrast(self, other: Rgb) -> f64 {
        let (a, b) = (self.luminance(), other.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}

/// Every color a page or control uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    /// Page background behind the grouped surfaces.
    pub canvas: Rgb,
    /// Cards, lists and grouped settings.
    pub surface: Rgb,
    pub border: Rgb,
    /// Titles and row names.
    pub text: Rgb,
    /// Hints, metadata and column headers.
    pub body: Rgb,
    /// Jade text and glyphs on the canvas or a surface.
    pub accent: Rgb,
    /// Filled primary actions, with `on_action` text.
    pub action: Rgb,
    pub action_hover: Rgb,
    pub action_pressed: Rgb,
    pub on_action: Rgb,
    /// Pale jade: the safe chat banner, selected rows and positive chips.
    pub tint: Rgb,
    /// Neutral chips and secondary control fills.
    pub chip: Rgb,
    pub danger: Rgb,
    pub warning: Rgb,
    /// Filled actions that remove something, with `on_action` text.
    pub destructive: Rgb,
    pub destructive_hover: Rgb,
    pub destructive_pressed: Rgb,
    /// Pale callout backgrounds behind `warning` and `danger` text.
    pub warning_tint: Rgb,
    pub danger_tint: Rgb,
    /// The ink sidebar, the same in both appearances.
    pub sidebar: Rgb,
    pub sidebar_selected: Rgb,
    pub sidebar_panel: Rgb,
    pub sidebar_text: Rgb,
    pub sidebar_body: Rgb,
    /// Bright jade for glyphs and the connect action on the sidebar.
    pub sidebar_accent: Rgb,
    pub on_sidebar_accent: Rgb,
}

const LIGHT: Palette = Palette {
    dark: false,
    canvas: Rgb::hex(0xF5F8FB),
    surface: Rgb::hex(0xFFFFFF),
    border: Rgb::hex(0xDEE6EE),
    text: Rgb::hex(0x122237),
    body: Rgb::hex(0x55697F),
    accent: Rgb::hex(0x087563),
    action: Rgb::hex(0x087B67),
    action_hover: Rgb::hex(0x076E5C),
    action_pressed: Rgb::hex(0x055E4F),
    on_action: Rgb::hex(0xFFFFFF),
    tint: Rgb::hex(0xE5F7F1),
    chip: Rgb::hex(0xEDF2F7),
    danger: Rgb::hex(0xB42318),
    warning: Rgb::hex(0x9A5B00),
    destructive: Rgb::hex(0xB42318),
    destructive_hover: Rgb::hex(0x9F1F15),
    destructive_pressed: Rgb::hex(0x861A12),
    warning_tint: Rgb::hex(0xFFF4E0),
    danger_tint: Rgb::hex(0xFDECEA),
    sidebar: Rgb::hex(0x101F33),
    sidebar_selected: Rgb::hex(0x183F48),
    sidebar_panel: Rgb::hex(0x182A40),
    sidebar_text: Rgb::hex(0xEEF4FA),
    sidebar_body: Rgb::hex(0xA9BACC),
    sidebar_accent: Rgb::hex(0x55E6C0),
    on_sidebar_accent: Rgb::hex(0x0B2A26),
};

const DARK: Palette = Palette {
    dark: true,
    canvas: Rgb::hex(0x0F1822),
    surface: Rgb::hex(0x17222E),
    border: Rgb::hex(0x2A3846),
    text: Rgb::hex(0xEAF0F6),
    body: Rgb::hex(0xA2B2C3),
    accent: Rgb::hex(0x5FD9B6),
    action: Rgb::hex(0x0A7F6A),
    action_hover: Rgb::hex(0x08735F),
    action_pressed: Rgb::hex(0x065E4E),
    on_action: Rgb::hex(0xFFFFFF),
    tint: Rgb::hex(0x143129),
    chip: Rgb::hex(0x22303E),
    danger: Rgb::hex(0xFF8A80),
    warning: Rgb::hex(0xF2B45A),
    destructive: Rgb::hex(0xB3261E),
    destructive_hover: Rgb::hex(0x9F2119),
    destructive_pressed: Rgb::hex(0x871C15),
    warning_tint: Rgb::hex(0x2E2414),
    danger_tint: Rgb::hex(0x341B1C),
    sidebar: Rgb::hex(0x0A1524),
    sidebar_selected: Rgb::hex(0x16383F),
    sidebar_panel: Rgb::hex(0x13233A),
    sidebar_text: Rgb::hex(0xEEF4FA),
    sidebar_body: Rgb::hex(0xA9BACC),
    sidebar_accent: Rgb::hex(0x55E6C0),
    on_sidebar_accent: Rgb::hex(0x0B2A26),
};

impl Palette {
    pub const fn new(dark: bool) -> Palette {
        if dark {
            DARK
        } else {
            LIGHT
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG AA for normal text.
    const AA: f64 = 4.5;

    #[test]
    fn every_text_pair_is_readable_in_both_appearances() {
        for p in [Palette::new(false), Palette::new(true)] {
            let pairs = [
                ("text on canvas", p.text, p.canvas),
                ("text on surface", p.text, p.surface),
                ("text on tint", p.text, p.tint),
                ("body on canvas", p.body, p.canvas),
                ("body on surface", p.body, p.surface),
                ("body on chip", p.body, p.chip),
                ("accent on surface", p.accent, p.surface),
                ("accent on tint", p.accent, p.tint),
                ("accent on canvas", p.accent, p.canvas),
                ("action label", p.on_action, p.action),
                ("hovered action label", p.on_action, p.action_hover),
                ("pressed action label", p.on_action, p.action_pressed),
                ("danger on surface", p.danger, p.surface),
                ("warning on surface", p.warning, p.surface),
                ("destructive label", p.on_action, p.destructive),
                (
                    "hovered destructive label",
                    p.on_action,
                    p.destructive_hover,
                ),
                (
                    "pressed destructive label",
                    p.on_action,
                    p.destructive_pressed,
                ),
                ("text on warning tint", p.text, p.warning_tint),
                ("warning on warning tint", p.warning, p.warning_tint),
                ("text on danger tint", p.text, p.danger_tint),
                ("danger on danger tint", p.danger, p.danger_tint),
                ("body on warning tint", p.body, p.warning_tint),
                ("body on danger tint", p.body, p.danger_tint),
                ("body on tint", p.body, p.tint),
                ("sidebar text", p.sidebar_text, p.sidebar),
                ("sidebar text, selected", p.sidebar_text, p.sidebar_selected),
                ("sidebar text, panel", p.sidebar_text, p.sidebar_panel),
                ("sidebar hint", p.sidebar_body, p.sidebar),
                ("sidebar hint, panel", p.sidebar_body, p.sidebar_panel),
                ("sidebar accent", p.sidebar_accent, p.sidebar_selected),
                ("connect label", p.on_sidebar_accent, p.sidebar_accent),
            ];
            for (name, fg, bg) in pairs {
                let ratio = fg.contrast(bg);
                assert!(ratio >= AA, "{name} (dark: {}): {ratio:.2}", p.dark);
            }
        }
    }

    #[test]
    fn contrast_matches_known_values() {
        let white = Rgb::hex(0xFFFFFF);
        assert!((white.contrast(Rgb::hex(0x000000)) - 21.).abs() < 0.01);
        assert!((white.contrast(white) - 1.).abs() < 1e-9);
        // The review's reference values.
        assert!((Rgb::hex(0x5B7087).contrast(Rgb::hex(0xF5F8FB)) - 4.79).abs() < 0.05);
        assert!((white.contrast(Rgb::hex(0x087B67)) - 5.20).abs() < 0.05);
    }

    #[test]
    fn surfaces_stand_apart_from_the_canvas() {
        for p in [Palette::new(false), Palette::new(true)] {
            assert_ne!(p.surface, p.canvas);
            assert_ne!(p.border, p.surface);
            assert_ne!(p.sidebar_selected, p.sidebar);
        }
    }
}
