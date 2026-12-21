//! Pure layout math for the main window (AppKit coordinates: origin at the
//! bottom left). Every frame derives from the current content size, so a
//! resize or zoom only recomputes numbers and never reads settings again.

/// The window size before it scales with the screen (0.9 to 0.9.3); the
/// opening size is at least this where the screen has room.
pub const OPENING_FLOOR: (f64, f64) = (1120., 780.);
/// The opening size on very large displays.
const OPENING_MAX: (f64, f64) = (1920., 1200.);
/// The share of the screen's visible area the window opens at, per side.
const OPENING_SHARE: (f64, f64) = (0.72, 0.76);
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
/// the reply column; the reply mode then joins the row's second line and
/// a small button before the command opens the same choice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub compact: bool,
    pub icon_x: f64,
    pub text_x: f64,
    pub text_w: f64,
    pub chip_x: f64,
    pub chip_w: f64,
    /// The compact stand-in for the chip; zero width when the chip shows.
    pub files_x: f64,
    pub files_w: f64,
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
    let files_w = if compact { 36. } else { 0. };
    let files_x = command_x - 8. - files_w;
    let text_x = pad + 36. + 14.;
    let text_end = if compact { files_x } else { chip_x };
    Columns {
        compact,
        icon_x: pad,
        text_x,
        text_w: (text_end - 12. - text_x).max(80.),
        chip_x,
        chip_w,
        files_x,
        files_w,
        command_x,
        command_w,
        action_x,
        action_w,
    }
}

/// The first size: a share of the screen's visible area, at least the
/// floor where it fits, at most the maximum, never under the minimum.
pub fn opening_size(screen: Frame) -> (f64, f64) {
    let side = |room: f64, share: f64, floor: f64, max: f64, min: f64| {
        let cap = (room * SCREEN_SHARE).floor();
        (room * share).floor().max(floor.min(cap)).min(max).max(min)
    };
    (
        side(
            screen.w,
            OPENING_SHARE.0,
            OPENING_FLOOR.0,
            OPENING_MAX.0,
            MIN_SIZE.0,
        ),
        side(
            screen.h,
            OPENING_SHARE.1,
            OPENING_FLOOR.1,
            OPENING_MAX.1,
            MIN_SIZE.1,
        ),
    )
}

/// Where the window starts. A frame saved by this version is used as is,
/// even one the user made smaller. A frame from an earlier version is
/// enlarged once to the opening size where it is smaller, keeping its
/// larger sides and its place on `screen`, the display it was restored to.
/// Otherwise the opening size, centered. `fit_onscreen` runs afterwards.
pub fn start_frame(saved: Option<Frame>, older: Option<Frame>, screen: Frame) -> Frame {
    let (open_w, open_h) = opening_size(screen);
    match (saved, older) {
        (Some(saved), _) => saved,
        (None, Some(old)) => {
            let w = old.w.max(open_w).min(screen.w);
            let h = old.h.max(open_h).min(screen.h);
            let centre = (old.x + old.w / 2., old.y + old.h / 2.);
            let x = (centre.0 - w / 2.).min(screen.right() - w).max(screen.x);
            let y = (centre.1 - h / 2.).min(screen.top() - h).max(screen.y);
            Frame::new(x, y, w, h)
        }
        (None, None) => Frame::new(
            (screen.x + (screen.w - open_w) / 2.).round(),
            (screen.y + (screen.h - open_h) / 2.).round(),
            open_w,
            open_h,
        ),
    }
}

/// Moves a restored window onto the nearest screen and shrinks it if a
/// display became smaller. `screens` are visible frames.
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

    const SIZES: [(f64, f64); 4] = [MIN_SIZE, OPENING_FLOOR, (1280., 860.), (2560., 1400.)];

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
            layout(OPENING_FLOOR.0, OPENING_FLOOR.1).sidebar.w,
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
            let text_end = if c.compact { c.files_x } else { c.chip_x };
            assert!(c.text_x + c.text_w <= text_end);
            assert!(c.compact || c.chip_x + c.chip_w <= c.command_x);
            // Changes and files stay reachable at every width.
            assert!(c.chip_w > 0. || c.files_w >= 36., "{c:?}");
            assert!(c.files_x + c.files_w <= c.command_x);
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
    fn the_window_opens_at_a_share_of_the_screen() {
        // A 14" laptop at its default scaling.
        assert_eq!(
            opening_size(Frame::new(0., 0., 2056., 1290.)),
            (1480., 980.)
        );
        // A wide monitor reaches the maximum.
        assert_eq!(
            opening_size(Frame::new(0., 0., 3008., 1692.)),
            (1920., 1200.)
        );
        let roomy = Frame::new(0., 0., 1728., 1080.);
        assert_eq!(opening_size(roomy), (1244., 820.));
        // Small screens keep the former size where it fits, under 92%.
        assert_eq!(opening_size(Frame::new(0., 0., 1440., 875.)), (1120., 780.));
        assert_eq!(opening_size(Frame::new(0., 0., 1280., 775.)), (1120., 713.));
        assert_eq!(
            opening_size(Frame::new(0., 0., 640., 480.)),
            MIN_SIZE,
            "never under the minimum"
        );
        for screen in [
            Frame::new(0., 0., 2056., 1290.),
            Frame::new(0., 0., 1280., 775.),
            roomy,
        ] {
            let (w, h) = opening_size(screen);
            assert!(w <= screen.w * SCREEN_SHARE && h <= screen.h * SCREEN_SHARE);
        }
    }

    #[test]
    fn a_new_start_is_centered_at_the_opening_size() {
        let laptop = Frame::new(0., 25., 2056., 1290.);
        let start = start_frame(None, None, laptop);
        assert_eq!((start.w, start.h), (1480., 980.));
        assert!(laptop.contains(&start), "{start:?}");
        assert_eq!(start.x, ((2056. - 1480.) / 2_f64).round());
    }

    #[test]
    fn an_older_frame_is_enlarged_once_on_its_own_display() {
        let main = Frame::new(0., 0., 2056., 1290.);
        // A small 0.9.3 frame grows around its centre and stays on screen.
        let small = Frame::new(100., 100., 1120., 780.);
        let grown = start_frame(None, Some(small), main);
        assert_eq!((grown.w, grown.h), (1480., 980.));
        assert!(main.contains(&grown), "{grown:?}");
        // Sides already larger are kept.
        let wide = Frame::new(0., 0., 1900., 900.);
        let grown = start_frame(None, Some(wide), main);
        assert_eq!((grown.w, grown.h), (1900., 980.));
        // On a second display to the left, it stays there.
        let side = Frame::new(-3008., 0., 3008., 1692.);
        let there = Frame::new(-2000., 200., 1120., 780.);
        let grown = start_frame(None, Some(there), side);
        assert_eq!((grown.w, grown.h), (1920., 1200.));
        assert!(side.contains(&grown), "{grown:?}");
        // Never larger than the display.
        let huge = Frame::new(0., 0., 4000., 3000.);
        let grown = start_frame(None, Some(huge), main);
        assert!(main.contains(&grown), "{grown:?}");
    }

    #[test]
    fn a_frame_saved_by_this_version_is_kept_even_if_smaller() {
        let main = Frame::new(0., 0., 2056., 1290.);
        let dragged = Frame::new(300., 200., 700., 520.);
        let older = Frame::new(0., 0., 1120., 780.);
        assert_eq!(start_frame(Some(dragged), Some(older), main), dragged);
        let large = Frame::new(0., 0., 2000., 1250.);
        assert_eq!(start_frame(Some(large), None, main), large);
    }
}
