//! Pure layout math for the main window (AppKit coordinates: origin at the
//! bottom left). Every frame derives from the current content size, so a
//! resize or zoom only recomputes numbers and never reads settings again.

pub const DEFAULT_SIZE: (f64, f64) = (820., 590.);
pub const MIN_SIZE: (f64, f64) = (660., 510.);
pub const SIDEBAR_MIN: f64 = 152.;
pub const SIDEBAR_MAX: f64 = 168.;
pub const MARGIN: f64 = 20.;
/// Page title plus one hint line.
pub const HEADER: f64 = 86.;
pub const FOOTER: f64 = 40.;
pub const ROW: f64 = 62.;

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

    /// A frame inset on every side.
    pub fn inset(&self, dx: f64, dy: f64) -> Frame {
        Frame::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2. * dx).max(0.),
            (self.h - 2. * dy).max(0.),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub width: f64,
    pub height: f64,
    pub sidebar: Frame,
    /// Title, one hint and the page actions.
    pub header: Frame,
    pub body: Frame,
    /// The close-versus-quit hint.
    pub footer: Frame,
}

/// Frames for a content size; smaller sizes are treated as the minimum.
pub fn layout(width: f64, height: f64) -> Layout {
    let width = width.max(MIN_SIZE.0);
    let height = height.max(MIN_SIZE.1);
    let side = (width * 0.2).clamp(SIDEBAR_MIN, SIDEBAR_MAX).round();
    let x = side + MARGIN;
    let w = width - x - MARGIN;
    let footer = Frame::new(x, 10., w, FOOTER - 14.);
    let header = Frame::new(x, height - HEADER - 14., w, HEADER);
    let body = Frame::new(x, FOOTER, w, header.y - 10. - FOOTER);
    Layout {
        width,
        height,
        sidebar: Frame::new(0., 0., side, height),
        header,
        body,
        footer,
    }
}

/// Horizontal slots inside one list row of width `w`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub icon_x: f64,
    pub text_x: f64,
    pub text_w: f64,
    pub command_x: f64,
    pub command_w: f64,
    pub action_x: f64,
    pub action_w: f64,
}

pub fn columns(w: f64) -> Columns {
    let pad = 14.;
    let action_w = 84.;
    let action_x = w - pad - action_w;
    let command_w = (w * 0.27).clamp(132., 230.).round();
    let command_x = action_x - 8. - command_w;
    let text_x = pad + 36. + 12.;
    Columns {
        icon_x: pad,
        text_x,
        text_w: (command_x - 12. - text_x).max(80.),
        command_x,
        command_w,
        action_x,
        action_w,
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
            for f in [l.sidebar, l.header, l.body, l.footer] {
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
            ] {
                assert!(!a.overlaps(&b), "{w}x{h} {a:?} {b:?}");
            }
            assert!(l.body.w >= 420. && l.body.h >= 300., "{w}x{h} {:?}", l.body);
        }
    }

    #[test]
    fn smaller_sizes_use_the_minimum() {
        assert_eq!(layout(10., 10.), layout(MIN_SIZE.0, MIN_SIZE.1));
    }

    #[test]
    fn rows_use_the_real_space() {
        let small = layout(MIN_SIZE.0, MIN_SIZE.1);
        let big = layout(1280., 860.);
        assert!(rows_visible(big.body.h, ROW) > rows_visible(small.body.h, ROW));
        assert!(rows_visible(small.body.h, ROW) >= 4);
        // Card inset (4) plus the widest legacy scroll bar gutter (20).
        let gutter = 24.;
        let (a, b) = (columns(small.body.w - gutter), columns(big.body.w - gutter));
        assert!(b.text_w > a.text_w, "longer names when wider");
        assert!(name_chars(b.text_w) > name_chars(a.text_w));
        for (w, c) in [(small.body.w - gutter, a), (big.body.w - gutter, b)] {
            assert!(c.text_x + c.text_w <= c.command_x);
            assert!(c.command_x + c.command_w <= c.action_x);
            assert!(c.action_x + c.action_w <= w);
            assert!(c.text_w >= 128., "{c:?}");
        }
    }

    #[test]
    fn restored_frames_stay_on_a_screen() {
        let main = Frame::new(0., 0., 1440., 875.);
        let side = Frame::new(1440., 0., 1920., 1055.);
        let window = Frame::new(100., 100., 820., 590.);
        assert_eq!(fit_onscreen(window, &[main, side]), window);
        // A display that was unplugged.
        let gone = Frame::new(4000., 300., 820., 590.);
        let fitted = fit_onscreen(gone, &[main, side]);
        assert!(side.contains(&fitted), "{fitted:?}");
        // Partly off the edge.
        let edge = Frame::new(1000., 600., 820., 590.);
        let fitted = fit_onscreen(edge, &[main]);
        assert!(main.contains(&fitted) && fitted.w == 820., "{fitted:?}");
        // Larger than a smaller display now.
        let tall = Frame::new(0., 0., 2000., 1200.);
        assert!(main.contains(&fit_onscreen(tall, &[main])));
        assert_eq!(fit_onscreen(window, &[]), window);
    }
}
