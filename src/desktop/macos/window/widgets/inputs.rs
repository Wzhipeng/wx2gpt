//! The native input families in one style: search, segments, text, dropdown
//! and switch. Each is large, says what it is to VoiceOver, and marks a
//! selection with the app's jade instead of the system accent. They stay
//! native controls, so keyboard focus, focus rings and input methods behave
//! as everywhere else on macOS.

use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAccessibility, NSColor, NSControlSize, NSPopUpButton, NSSearchField, NSSecureTextField,
    NSSegmentDistribution, NSSegmentSwitchTracking, NSSegmentedControl, NSSwitch, NSTextField,
    NSView,
};
use objc2_foundation::{NSArray, NSRect, NSString};

use crate::desktop::macos::window::style;

fn ns(s: &str) -> Retained<NSString> {
    NSString::from_str(s)
}

/// A search field whose hint is also its spoken name. Results follow each
/// keystroke.
pub fn search(mtm: MainThreadMarker, frame: NSRect, hint: &str) -> Retained<NSSearchField> {
    let field = NSSearchField::initWithFrame(mtm.alloc(), frame);
    field.setControlSize(NSControlSize::Large);
    set_search_hint(&field, hint, hint);
    field.setSendsWholeSearchString(false);
    field
}

/// The visible hint can be shorter than the spoken one in a narrow field.
pub fn set_search_hint(field: &NSSearchField, shown: &str, spoken: &str) {
    field.setPlaceholderString(Some(&ns(shown)));
    field.setAccessibilityLabel(Some(&ns(spoken)));
}

/// Equal-width segments choosing one of `titles`.
pub fn segments(
    mtm: MainThreadMarker,
    titles: &[&str],
    label: &str,
) -> Retained<NSSegmentedControl> {
    let titles: Vec<Retained<NSString>> = titles.iter().map(|t| ns(t)).collect();
    let control = unsafe {
        NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
            &NSArray::from_retained_slice(&titles),
            NSSegmentSwitchTracking::SelectOne,
            None,
            None,
            mtm,
        )
    };
    control.setControlSize(NSControlSize::Large);
    control.setSegmentDistribution(NSSegmentDistribution::FillEqually);
    control.setAccessibilityLabel(Some(&ns(label)));
    tint(&control);
    control
}

/// Sets new titles and returns the width they need with every segment as
/// wide as the widest. Widths from an earlier layout are cleared first, so
/// a language switch or a new count is measured afresh.
pub fn retitle_segments(control: &NSSegmentedControl, titles: &[String]) -> f64 {
    for (i, title) in (0..).zip(titles) {
        control.setLabel_forSegment(&ns(title), i);
        control.setWidth_forSegment(0., i);
    }
    control.intrinsicContentSize().width
}

/// Gives every segment the same explicit width so the segments fill at
/// most `width`, measured against the control's own borders; returns the
/// width the control then paints. Titles never outgrow its background.
pub fn fill_segments(control: &NSSegmentedControl, width: f64) -> f64 {
    let n = control.segmentCount();
    if n <= 0 {
        return width;
    }
    for i in 0..n {
        control.setWidth_forSegment(1., i);
    }
    let borders = control.intrinsicContentSize().width - n as f64;
    let each = ((width - borders) / n as f64).floor();
    for i in 0..n {
        control.setWidth_forSegment(each, i);
    }
    each * n as f64 + borders
}

/// Marks the chosen segment with the current palette's jade; called again
/// after a light or dark switch.
pub fn tint(control: &NSSegmentedControl) {
    control.setSelectedSegmentBezelColor(Some(&style::color(style::current().action)));
}

/// A one-line text input, hidden as dots when `secure`.
pub fn text(
    mtm: MainThreadMarker,
    secure: bool,
    value: &str,
    placeholder: &str,
    label: &str,
) -> Retained<NSTextField> {
    let field: Retained<NSTextField> = if secure {
        Retained::into_super(NSSecureTextField::new(mtm))
    } else {
        NSTextField::new(mtm)
    };
    // Text centred in a field as tall as the other large controls.
    let cell = super::field_cell::new(mtm, secure);
    cell.setFont(field.font().as_deref());
    cell.setTextColor(Some(&NSColor::controlTextColor()));
    cell.setBackgroundColor(Some(&NSColor::textBackgroundColor()));
    field.setCell(Some(&cell));
    field.setControlSize(NSControlSize::Large);
    field.setUsesSingleLineMode(true);
    field.setStringValue(&ns(value));
    field.setPlaceholderString(Some(&ns(placeholder)));
    field.setAccessibilityLabel(Some(&ns(label)));
    field
}

/// A pop-up menu of `titles` with `chosen` selected.
pub fn dropdown(
    mtm: MainThreadMarker,
    frame: NSRect,
    titles: &[String],
    chosen: usize,
    label: &str,
) -> Retained<NSPopUpButton> {
    let pop = NSPopUpButton::initWithFrame_pullsDown(mtm.alloc(), frame, false);
    pop.setControlSize(NSControlSize::Large);
    for t in titles {
        pop.addItemWithTitle(&ns(t));
    }
    pop.selectItemAtIndex(chosen.min(titles.len().saturating_sub(1)) as isize);
    pop.setAccessibilityLabel(Some(&ns(label)));
    pop
}

/// Tab moves through `views` in this order, and Shift-Tab back, wrapping
/// around. Views that can't take focus are skipped by AppKit.
pub fn key_loop(views: &[&NSView]) {
    for (i, view) in views.iter().enumerate() {
        let next = views[(i + 1) % views.len()];
        // SAFETY: the key view link isn't retained; every view here stays
        // in the same window, held by its superview, as long as the link.
        unsafe { view.setNextKeyView(Some(next)) };
    }
}

/// An on/off switch named after the setting it changes.
pub fn switch(
    mtm: MainThreadMarker,
    frame: NSRect,
    on: bool,
    enabled: bool,
    label: &str,
) -> Retained<NSSwitch> {
    let toggle = NSSwitch::initWithFrame(mtm.alloc(), frame);
    toggle.setState(isize::from(on));
    toggle.setEnabled(enabled);
    toggle.setAccessibilityLabel(Some(&ns(label)));
    toggle
}
