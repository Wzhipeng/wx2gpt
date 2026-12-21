//! Pure placement math (AppKit coordinates: origin at the bottom left, so
//! displays left of or below the main one have negative origins).

use crate::desktop::macos::window::layout::Frame;

/// The bottom-left origin for a window of `w` × `h`, centred on both axes
/// over `owner` and kept inside `visible` (a display's area without the
/// menu bar and the Dock). A window taller or wider than `visible` keeps
/// its top and left edge visible, where the title and first actions are.
pub fn centered(w: f64, h: f64, owner: Frame, visible: Frame) -> (f64, f64) {
    let x = owner.x + (owner.w - w) / 2.;
    let y = owner.y + (owner.h - h) / 2.;
    let x = if w >= visible.w {
        visible.x
    } else {
        x.clamp(visible.x, visible.right() - w)
    };
    let y = if h >= visible.h {
        visible.top() - h
    } else {
        y.clamp(visible.y, visible.top() - h)
    };
    // Whole points keep text sharp.
    (x.round(), y.round())
}

/// The visible area of the display showing `owner`: the one holding its
/// centre, else the one it overlaps most, else the nearest. `screens` are
/// each display's (frame, visible frame).
pub fn display_for(owner: Frame, screens: &[(Frame, Frame)]) -> Option<Frame> {
    let (cx, cy) = (owner.x + owner.w / 2., owner.y + owner.h / 2.);
    let holds = |s: &Frame| cx >= s.x && cx < s.right() && cy >= s.y && cy < s.top();
    let overlap = |s: &Frame| {
        let w = (s.right().min(owner.right()) - s.x.max(owner.x)).max(0.);
        let h = (s.top().min(owner.top()) - s.y.max(owner.y)).max(0.);
        w * h
    };
    let distance = |s: &Frame| {
        let dx = cx - (s.x + s.w / 2.);
        let dy = cy - (s.y + s.h / 2.);
        dx * dx + dy * dy
    };
    screens
        .iter()
        .find(|(frame, _)| holds(frame))
        .or_else(|| {
            screens
                .iter()
                .filter(|(frame, _)| overlap(frame) > 0.)
                .max_by(|a, b| overlap(&a.0).total_cmp(&overlap(&b.0)))
        })
        .or_else(|| {
            screens
                .iter()
                .min_by(|a, b| distance(&a.0).total_cmp(&distance(&b.0)))
        })
        .map(|(_, visible)| *visible)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 1440 × 900 display with a 25 pt menu bar and a 70 pt Dock.
    const MAIN: (Frame, Frame) = (
        Frame::new(0., 0., 1440., 900.),
        Frame::new(0., 70., 1440., 805.),
    );
    /// A display to the left and below, so its origin is negative.
    const LEFT: (Frame, Frame) = (
        Frame::new(-1920., -300., 1920., 1080.),
        Frame::new(-1920., -300., 1920., 1055.),
    );

    #[test]
    fn a_dialog_is_centred_on_both_axes_over_its_owner() {
        let owner = Frame::new(200., 100., 1000., 700.);
        let (x, y) = centered(400., 300., owner, MAIN.1);
        assert_eq!((x, y), (500., 300.));
        // Same centre as the owner, not near its top.
        assert_eq!(x + 200., owner.x + owner.w / 2.);
        assert_eq!(y + 150., owner.y + owner.h / 2.);
    }

    #[test]
    fn a_dialog_stays_clear_of_the_menu_bar_and_the_dock() {
        // Owner pushed up under the menu bar: the dialog's top stays below it.
        let high = Frame::new(400., 600., 600., 290.);
        let (_, y) = centered(400., 500., high, MAIN.1);
        assert_eq!(y + 500., MAIN.1.top());
        // Owner dragged down onto the Dock: the dialog stays above the Dock.
        let low = Frame::new(400., -200., 600., 300.);
        let (_, y) = centered(400., 300., low, MAIN.1);
        assert_eq!(y, MAIN.1.y);
        // Owner mostly off the right edge.
        let right = Frame::new(1300., 300., 800., 400.);
        let (x, _) = centered(400., 300., right, MAIN.1);
        assert_eq!(x + 400., MAIN.1.right());
    }

    #[test]
    fn negative_origins_and_the_owners_display_are_respected() {
        let owner = Frame::new(-1500., -100., 1000., 700.);
        let visible = display_for(owner, &[MAIN, LEFT]).unwrap();
        assert_eq!(visible, LEFT.1);
        let (x, y) = centered(400., 300., owner, visible);
        assert_eq!((x, y), (-1200., 100.));
        assert!(x >= LEFT.1.x && x + 400. <= LEFT.1.right());
    }

    #[test]
    fn a_dialog_taller_than_a_short_screen_keeps_its_top_visible() {
        let short = Frame::new(0., 40., 1280., 560.);
        let owner = Frame::new(100., 40., 1000., 560.);
        let (x, y) = centered(500., 700., owner, short);
        assert_eq!(y + 700., short.top());
        assert_eq!(x, 350.);
        let (x, _) = centered(1400., 300., owner, short);
        assert_eq!(x, short.x);
    }

    #[test]
    fn the_display_is_the_one_holding_the_owner_or_the_nearest() {
        // Centre on the main display even though it touches the left one.
        let straddling = Frame::new(-200., 200., 800., 500.);
        assert_eq!(display_for(straddling, &[LEFT, MAIN]), Some(MAIN.1));
        // Centre off every display: the one it overlaps most.
        let edge = Frame::new(1300., 800., 400., 300.);
        assert_eq!(display_for(edge, &[LEFT, MAIN]), Some(MAIN.1));
        // Nowhere near any display: the nearest.
        let away = Frame::new(-5000., 0., 300., 300.);
        assert_eq!(display_for(away, &[MAIN, LEFT]), Some(LEFT.1));
        assert_eq!(display_for(away, &[]), None);
    }

    #[test]
    fn a_nested_dialog_centres_over_the_dialog_it_opens_from() {
        let main = Frame::new(100., 100., 1200., 760.);
        let (px, py) = centered(560., 520., main, MAIN.1);
        let picker = Frame::new(px, py, 560., 520.);
        let (sx, sy) = centered(460., 260., picker, MAIN.1);
        assert_eq!(sx + 230., picker.x + 280.);
        assert_eq!(sy + 130., picker.y + 260.);
    }
}
