//! One grid for forms in panels and sheets: equal columns, and rows of a
//! caption over a control. Every control in a row has the same visible
//! height and left edge as its caption, so text fields, pop-ups and
//! segmented controls line up and share a centre line. Pure frame maths, so
//! it is tested without AppKit. y grows upward, as in AppKit.

use super::layout::Frame;

/// A caption line: 12 pt text.
pub const CAPTION_H: f64 = 16.;
/// From a caption to its control.
pub const CAPTION_GAP: f64 = 6.;
/// The visible height of every large input: text fields, pop-ups, segments.
pub const CONTROL_H: f64 = 28.;
/// A note of two caption lines at most.
pub const NOTE_H: f64 = 32.;
/// Between rows of fields.
pub const ROW_GAP: f64 = 14.;
/// Between columns.
pub const COLUMN_GAP: f64 = 16.;

/// `n` equal columns across `w` from `x`, each one's (x, width). Widths are
/// whole points; any remainder goes to the last column so the right edge
/// stays exact.
pub fn columns(x: f64, w: f64, n: usize) -> Vec<(f64, f64)> {
    if n == 0 {
        return Vec::new();
    }
    let gaps = COLUMN_GAP * (n - 1) as f64;
    let each = ((w - gaps) / n as f64).floor().max(0.);
    (0..n)
        .map(|i| {
            let left = x + i as f64 * (each + COLUMN_GAP);
            let width = if i + 1 == n { x + w - left } else { each };
            (left, width.max(0.))
        })
        .collect()
}

/// One captioned control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Field {
    pub caption: Frame,
    pub control: Frame,
}

/// A caption whose top is at `top`, and its control below.
pub fn field((x, w): (f64, f64), top: f64) -> Field {
    let caption = Frame::new(x, top - CAPTION_H, w, CAPTION_H);
    let control = Frame::new(x, caption.y - CAPTION_GAP - CONTROL_H, w, CONTROL_H);
    Field { caption, control }
}

/// The frame for a text field showing `visible`: AppKit paints a text
/// field's bezel 1 pt outside its frame, unlike pop-ups and segments, so the
/// frame is inset by that much to paint exactly the grid's rect.
pub fn text_field(visible: Frame) -> Frame {
    Frame::new(
        visible.x + TEXT_BEZEL,
        visible.y + TEXT_BEZEL,
        visible.w - 2. * TEXT_BEZEL,
        visible.h - 2. * TEXT_BEZEL,
    )
}

/// How far a text field's bezel paints outside its frame.
const TEXT_BEZEL: f64 = 1.;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_are_equal_whole_and_end_exactly() {
        let cols = columns(24., 572., 2);
        assert_eq!(cols, vec![(24., 278.), (318., 278.)]);
        let odd = columns(10., 301., 2);
        assert_eq!(odd[0].1, 142.);
        assert_eq!(odd[1].0 + odd[1].1, 311., "the right edge stays exact");
        assert!(columns(0., 100., 0).is_empty());
    }

    #[test]
    fn a_row_shares_captions_edges_heights_and_centres() {
        let [left, right] = columns(24., 572., 2)[..] else {
            panic!("two columns")
        };
        let (a, b) = (field(left, 300.), field(right, 300.));
        assert_eq!(a.caption.x, a.control.x, "control starts under its caption");
        assert_eq!(a.control.w, b.control.w, "equal visible widths");
        assert_eq!(a.control.h, CONTROL_H);
        let centre = |f: Frame| f.y + f.h / 2.;
        assert_eq!(centre(a.control), centre(b.control));
        assert_eq!(a.caption.y - a.control.y - a.control.h, CAPTION_GAP);
        let text = text_field(a.control);
        assert_eq!(
            (text.x - 1., text.y - 1., text.w + 2., text.h + 2.),
            (a.control.x, a.control.y, a.control.w, a.control.h),
            "paints exactly the grid's rect"
        );
    }
}
