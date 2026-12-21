//! Pure layout math for the main window (AppKit coordinates: origin at the
//! bottom left). Every frame derives from the current content size, so a
//! resize or zoom only recomputes numbers and never reads settings again.

/// The opening size on a roomy display.
pub const DEFAULT_SIZE: (f64, f64) = (1120., 780.);
/// The opening size never takes more of the screen than this, per side.
const SCREEN_SHARE: f64 = 0.92;
pub const MIN_SIZE: (f64, f64) = (660., 510.);
pub const SIDEBAR_MIN: f64 = 152.;
pub const SIDEBAR_MAX: f64 = 196.;
/// Room for the window buttons above the sidebar brand and page titles.
pub const TITLEBAR: f64 = 30.;
/// Page title plus one subtitle line.
pub const HEADER: f64 = 62.;
/// The search and scope band on the Conversations page.
pub const TOOLBAR: f64 = 36.;
pub const FOOTER: f64 = 34.;
/// A conversation row.
pub const ROW: f64 = 64.;
/// Space between stacked regions.
pub const GAP: f64 = 16.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Frame {
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Frame {
        Frame { x, y, w, h }
    }

    pub fn top(&self) -> f64 {
        self.y + self.h
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn overlaps(&self, other: &Frame) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.top()
            && other.y < self.top()
    }

    pub fn contains(&self, other: &Frame) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.right() <= self.right() + 1e-9
            && other.top() <= self.top() + 1e-9
    }

    /// The part of this frame below `h` points taken from its top.
    pub fn below(&self, h: f64) -> Frame {
        Frame::new(self.x, self.y, self.w, (self.h - h).max(0.))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    pub sidebar: Frame,
    /// Title, one subtitle and the page actions.
    pub header: Frame,
    /// Search and scope, on pages that have them.
    pub toolbar: Frame,
    /// Everything between the header and the footer.
    pub body: Frame,
    /// The body below the toolbar.
    pub list: Frame,
    /// One line of help at the bottom.
    pub footer: Frame,
}

/// Frames for a content size; smaller sizes are treated as the minimum.
pub fn layout(width: f64, height: f64) -> Layout {
    let width = width.max(MIN_SIZE.0);
    let height = height.max(MIN_SIZE.1);
    let side = (width * 0.21).clamp(SIDEBAR_MIN, SIDEBAR_MAX).round();
    let margin = if width >= 900. { 30. } else { 22. };
    let x = side + margin;
    let w = width - x - margin;
    let footer = Frame::new(x, 10., w, FOOTER - 14.);
    let header = Frame::new(x, height - TITLEBAR - HEADER, w, HEADER);
    let body = Frame::new(x, FOOTER, w, header.y - GAP - FOOTER);
    let toolbar = Frame::new(x, body.top() - TOOLBAR, w, TOOLBAR);
    let list = body.below(TOOLBAR + GAP);
    Layout {
        width,
        height,
        sidebar: Frame::new(0., 0., side, height),
        header,
        toolbar,
        body,
        list,
        footer,
    }
}

/// Horizontal slots inside one list row of width `w`. Narrow lists drop
/// the reply column; the reply mode then joins the row's second line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub compact: bool,
    pub icon_x: f64,
    pub text_x: f64,
    pub text_w: f64,
    pub chip_x: f64,
    pub chip_w: f64,
    pub command_x: f64,
    pub command_w: f64,
    pub action_x: f64,
    pub action_w: f64,
}

pub fn columns(w: f64) -> Columns {
    let pad = 16.;
    let action_w = 36.;
    let action_x = w - pad - action_w;
    let compact = w < 600.;
    let command_w = (w * 0.26).clamp(124., 210.).round();
    let command_x = action_x - 10. - command_w;
    let chip_w = if compact { 0. } else { 104. };
    let chip_x = command_x - 14. - chip_w;
    let text_x = pad + 36. + 14.;
    let text_end = if compact { command_x } else { chip_x };
    Columns {
        compact,
        icon_x: pad,
        text_x,
        text_w: (text_end - 12. - text_x).max(80.),
        chip_x,
        chip_w,
        command_x,
        command_w,
        action_x,
        action_w,
    }
}

/// Moves a restored window onto the nearest screen and shrinks it if a
/// display became smaller. `screens` are visible frames.
/// The first size: the default, capped to a share of the screen's visible
/// area, but never under the minimum.
pub fn opening_size(screen: Frame) -> (f64, f64) {
    let side =
        |default: f64, room: f64, min: f64| (default.min(room * SCREEN_SHARE)).max(min).round();
    (
        side(DEFAULT_SIZE.0, screen.w, MIN_SIZE.0),
        side(DEFAULT_SIZE.1, screen.h, MIN_SIZE.1),
    )
}

/// The size for a first start of this version, or `None` to keep a frame
/// saved by an earlier version. Only a legacy frame at least as large as
/// the opening size on both sides is kept; a small one is not carried over.
pub fn first_start_size(legacy: Option<(f64, f64)>, screen: Frame) -> Option<(f64, f64)> {
    let size = opening_size(screen);
    match legacy {
        Some((w, h)) if w >= size.0 && h >= size.1 => None,
        _ => Some(size),
    }
}

pub fn fit_onscreen(window: Frame, screens: &[Frame]) -> Frame {
    if screens.is_empty() || screens.iter().any(|s| s.contains(&window)) {
        return window;
    }
    let centre = (window.x + window.w / 2., window.y + window.h / 2.);
    let distance = |s: &Frame| {
        let dx = (centre.0 - (s.x + s.w / 2.)).abs();
        let dy = (centre.1 - (s.y + s.h / 2.)).abs();
        dx * dx + dy * dy
    };
    let target = screens
        .iter()
        .filter(|s| s.overlaps(&window))
        .max_by(|a, b| overlap(a, &window).total_cmp(&overlap(b, &window)))
        .or_else(|| {
            screens
                .iter()
                .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        })
        .copied()
        .unwrap_or(screens[0]);
    let w = window.w.min(target.w);
    let h = window.h.min(target.h);
    let x = window.x.clamp(target.x, target.right() - w);
    let y = window.y.clamp(target.y, target.top() - h);
    Frame::new(x, y, w, h)
}

fn overlap(a: &Frame, b: &Frame) -> f64 {
    let w = (a.right().min(b.right()) - a.x.max(b.x)).max(0.);
    let h = (a.top().min(b.top()) - a.y.max(b.y)).max(0.);
    w * h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whole rows visible at once in a list of height `h`.
    fn rows_visible(h: f64, row: f64) -> usize {
        (h / row).floor().max(0.) as usize
    }

    /// Characters of a name that fit in `w` points of 14 pt text, used for
    /// truncation hints; AppKit still truncates the actual text.
    fn name_chars(w: f64) -> usize {
        (w / 7.5).floor().max(8.) as usize
    }

    const SIZES: [(f64, f64); 4] = [MIN_SIZE, DEFAULT_SIZE, (1280., 860.), (2560., 1400.)];

    #[test]
    fn regions_fit_without_overlap() {
        for (w, h) in SIZES {
            let l = layout(w, h);
            let all = Frame::new(0., 0., w, h);
            assert!(
                (SIDEBAR_MIN..=SIDEBAR_MAX).contains(&l.sidebar.w),
                "{w}x{h}"
            );
            for f in [l.sidebar, l.header, l.toolbar, l.body, l.list, l.footer] {
                assert!(all.contains(&f), "{w}x{h} {f:?}");
                assert!(f.w > 0. && f.h > 0.);
            }
            for (a, b) in [
                (l.sidebar, l.header),
                (l.sidebar, l.body),
                (l.sidebar, l.footer),
                (l.header, l.body),
                (l.body, l.footer),
                (l.header, l.footer),
                (l.toolbar, l.list),
            ] {
                assert!(!a.overlaps(&b), "{w}x{h} {a:?} {b:?}");
            }
            assert!(l.body.contains(&l.toolbar) && l.body.contains(&l.list));
            assert!(l.list.w >= 420. && l.list.h >= 280., "{w}x{h} {:?}", l.list);
        }
    }

    #[test]
    fn the_sidebar_is_wide_by_default_and_compact_when_narrow() {
        assert_eq!(
            layout(DEFAULT_SIZE.0, DEFAULT_SIZE.1).sidebar.w,
            SIDEBAR_MAX
        );
        assert_eq!(layout(MIN_SIZE.0, MIN_SIZE.1).sidebar.w, SIDEBAR_MIN);
    }

    #[test]
    fn smaller_sizes_use_the_minimum() {
        assert_eq!(layout(10., 10.), layout(MIN_SIZE.0, MIN_SIZE.1));
    }

    #[test]
    fn rows_use_the_real_space() {
        let small = layout(MIN_SIZE.0, MIN_SIZE.1);
        let big = layout(1280., 860.);
        assert!(rows_visible(big.list.h, ROW) > rows_visible(small.list.h, ROW));
        assert!(rows_visible(small.list.h, ROW) >= 3);
        // List border plus the widest legacy scroll bar gutter.
        let gutter = 22.;
        let (a, b) = (columns(small.list.w - gutter), columns(big.list.w - gutter));
        assert!(a.compact && !b.compact, "{a:?} {b:?}");
        assert!(b.text_w > a.text_w, "longer names when wider");
        assert!(name_chars(b.text_w) > name_chars(a.text_w));
        for (w, c) in [(small.list.w - gutter, a), (big.list.w - gutter, b)] {
            let text_end = if c.compact { c.command_x } else { c.chip_x };
            assert!(c.text_x + c.text_w <= text_end);
            assert!(c.compact || c.chip_x + c.chip_w <= c.command_x);
            assert!(c.command_x + c.command_w <= c.action_x);
            assert!(c.action_x + c.action_w <= w);
            assert!(c.text_w >= 120., "{c:?}");
        }
    }

    #[test]
    fn restored_frames_stay_on_a_screen() {
        let main = Frame::new(0., 0., 1440., 875.);
        let side = Frame::new(1440., 0., 1920., 1055.);
        let window = Frame::new(100., 100., 940., 660.);
        assert_eq!(fit_onscreen(window, &[main, side]), window);
        // A display that was unplugged.
        let gone = Frame::new(4000., 300., 940., 660.);
        let fitted = fit_onscreen(gone, &[main, side]);
        assert!(side.contains(&fitted), "{fitted:?}");
        // Partly off the edge.
        let edge = Frame::new(1000., 600., 940., 660.);
        let fitted = fit_onscreen(edge, &[main]);
        assert!(main.contains(&fitted) && fitted.w == 940., "{fitted:?}");
        // Larger than a smaller display now.
        let tall = Frame::new(0., 0., 2000., 1200.);
        assert!(main.contains(&fit_onscreen(tall, &[main])));
        assert_eq!(fit_onscreen(window, &[]), window);
    }

    #[test]
    fn the_window_opens_large_but_fits_the_screen() {
        let roomy = Frame::new(0., 0., 1728., 1080.);
        assert_eq!(opening_size(roomy), DEFAULT_SIZE);
        let laptop = Frame::new(0., 0., 1280., 775.);
        assert_eq!(opening_size(laptop), (1120., 713.));
        let tiny = Frame::new(0., 0., 640., 480.);
        assert_eq!(opening_size(tiny), MIN_SIZE, "never under the minimum");
    }

    #[test]
    fn an_old_small_frame_is_replaced_once_and_a_large_one_kept() {
        let roomy = Frame::new(0., 0., 1728., 1080.);
        assert_eq!(first_start_size(None, roomy), Some(DEFAULT_SIZE));
        assert_eq!(
            first_start_size(Some((820., 590.)), roomy),
            Some(DEFAULT_SIZE)
        );
        assert_eq!(
            first_start_size(Some((1200., 760.)), roomy),
            Some(DEFAULT_SIZE)
        );
        assert_eq!(first_start_size(Some((1300., 900.)), roomy), None);
    }
}
