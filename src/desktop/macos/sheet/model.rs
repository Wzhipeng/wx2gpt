//! What a sheet says and how its keys behave, without AppKit, so the safety
//! rules (Esc, Return and first focus) and the layout bounds are tested.

/// The color and weight of a callout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Neutral information.
    Info,
    /// A good outcome or a safe default.
    Ok,
    /// Something to read before going on: permissions, reconnects.
    Warning,
    /// Loss or widening: revokes, unpairing, more replies.
    Danger,
}

/// What the main action of a sheet does. It decides the button's look and
/// whether Return may press it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// A benign completion: Save, Done, Retry, Continue.
    Confirm,
    /// Opens access: grant, share, pair, allow.
    Grant,
    /// Lets an existing grant do more, such as text replies.
    Widen,
    /// Removes something: revoke, unpair, clear.
    Destructive,
}

impl Intent {
    /// Risky actions never answer Return and never get the first focus.
    pub fn risky(self) -> bool {
        !matches!(self, Intent::Confirm)
    }
}

/// Which button a sheet ended with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// Cancel, Back to edit or Close; also Esc.
    Safe,
    /// The main action.
    Primary,
}

impl Answer {
    pub(super) const ALL: [Answer; 2] = [Answer::Safe, Answer::Primary];

    pub(super) fn code(self) -> isize {
        match self {
            Answer::Safe => 1,
            Answer::Primary => 2,
        }
    }

    pub(super) fn from_code(code: isize) -> Answer {
        Answer::ALL
            .into_iter()
            .find(|a| a.code() == code)
            .unwrap_or(Answer::Safe)
    }
}

pub struct Callout {
    pub tone: Tone,
    pub headline: String,
    pub body: String,
}

/// A labeled value. `exact` values are paths, IDs and commands the owner
/// may want to check or copy: monospaced, wrapped anywhere, selectable.
pub struct Fact {
    pub label: String,
    pub value: String,
    pub exact: bool,
}

/// Lines behind a disclosure, closed at first.
pub struct Details {
    pub label: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldKind {
    /// Plain text, at most this many characters.
    Text(usize),
    /// A secret: never shown, cleared when the sheet closes.
    Secure,
    /// A whole number followed by its unit.
    Number(String),
    /// One of these titles; the value is the index.
    Choice(Vec<String>),
}

pub struct FieldGuide {
    pub page: crate::desktop::macos::setup_page::SetupPage,
    pub link: &'static str,
    pub hint: &'static str,
}

pub struct Field {
    pub guide: Option<FieldGuide>,
    pub label: String,
    pub kind: FieldKind,
    pub value: String,
    /// What Reset puts back.
    pub default: String,
    pub placeholder: String,
}

/// A refused form: the field to fix (if one) and what to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid {
    pub field: Option<usize>,
    pub why: String,
}

impl Invalid {
    pub fn at(field: usize, why: impl Into<String>) -> Invalid {
        Invalid {
            field: Some(field),
            why: why.into(),
        }
    }
}

/// One app sheet: a title and subtitle, a key callout, labeled facts,
/// optional details and fields, a note, then Reset, the safe action and
/// the main action.
pub struct Sheet {
    pub title: String,
    pub subtitle: String,
    pub callout: Option<Callout>,
    pub facts: Vec<Fact>,
    pub details: Option<Details>,
    pub fields: Vec<Field>,
    pub note: String,
    pub safe: Option<String>,
    pub primary: Option<(String, Intent)>,
    /// A Reset button for forms; it changes the draft only.
    pub reset: Option<String>,
}

impl Sheet {
    pub fn new(title: impl Into<String>) -> Sheet {
        Sheet {
            title: title.into(),
            subtitle: String::new(),
            callout: None,
            facts: Vec::new(),
            details: None,
            fields: Vec::new(),
            note: String::new(),
            safe: None,
            primary: None,
            reset: None,
        }
    }

    pub fn subtitle(mut self, text: impl Into<String>) -> Sheet {
        self.subtitle = text.into();
        self
    }

    pub fn callout(
        mut self,
        tone: Tone,
        headline: impl Into<String>,
        body: impl Into<String>,
    ) -> Sheet {
        self.callout = Some(Callout {
            tone,
            headline: headline.into(),
            body: body.into(),
        });
        self
    }

    pub fn fact(mut self, label: impl Into<String>, value: impl Into<String>) -> Sheet {
        self.facts.push(Fact {
            label: label.into(),
            value: value.into(),
            exact: false,
        });
        self
    }

    pub fn exact(mut self, label: impl Into<String>, value: impl Into<String>) -> Sheet {
        self.facts.push(Fact {
            label: label.into(),
            value: value.into(),
            exact: true,
        });
        self
    }

    /// Details with no lines are left out.
    pub fn details(mut self, label: impl Into<String>, lines: Vec<String>) -> Sheet {
        if !lines.is_empty() {
            self.details = Some(Details {
                label: label.into(),
                lines,
            });
        }
        self
    }

    pub fn field(mut self, field: Field) -> Sheet {
        self.fields.push(field);
        self
    }

    /// Adds a paragraph to the note above the actions.
    pub fn note(mut self, text: impl Into<String>) -> Sheet {
        let text = text.into();
        if !text.is_empty() {
            if !self.note.is_empty() {
                self.note.push_str("\n\n");
            }
            self.note.push_str(&text);
        }
        self
    }

    pub fn safe(mut self, title: impl Into<String>) -> Sheet {
        self.safe = Some(title.into());
        self
    }

    pub fn primary(mut self, title: impl Into<String>, role: Intent) -> Sheet {
        self.primary = Some((title.into(), role));
        self
    }

    pub fn reset(mut self, title: impl Into<String>) -> Sheet {
        self.reset = Some(title.into());
        self
    }

    pub fn keys(&self) -> Keys {
        keys(self.primary.as_ref().map(|(_, intent)| *intent))
    }

    /// The safe button's title. A risky sheet without one gets Cancel; a
    /// notice with only OK has none, and Esc then answers `Safe` as well.
    pub fn safe_title(&self, cancel: &str) -> Option<String> {
        match (&self.safe, &self.primary) {
            (Some(t), _) => Some(t.clone()),
            (None, Some((_, intent))) if intent.risky() => Some(cancel.to_owned()),
            _ => None,
        }
    }
}

/// The buttons Return and Esc press, and the one focused first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keys {
    pub enter: Option<Answer>,
    pub escape: Answer,
    pub focus: Option<Answer>,
}

/// Esc always takes the safe way out, in every language. Return confirms
/// only a benign action; for a grant, a widening or a removal it does
/// nothing and the first focus is on the safe button, so a stray key never
/// changes access. A risky sheet always has a safe button: the view adds
/// Cancel when none was given.
pub fn keys(primary: Option<Intent>) -> Keys {
    match primary {
        Some(intent) if intent.risky() => Keys {
            enter: None,
            escape: Answer::Safe,
            focus: Some(Answer::Safe),
        },
        Some(_) => Keys {
            enter: Some(Answer::Primary),
            escape: Answer::Safe,
            focus: None,
        },
        None => Keys {
            enter: None,
            escape: Answer::Safe,
            focus: None,
        },
    }
}

/// Content width and insets.
pub const WIDTH: f64 = 480.;
pub const INSET: f64 = 24.;
pub const BUTTON_HEIGHT: f64 = 34.;
pub const BUTTON_GAP: f64 = 10.;
/// Room kept free above and below a sheet on a short screen.
pub const SCREEN_MARGIN: f64 = 80.;
/// The shortest body a sheet shows before it scrolls.
pub const MIN_BODY: f64 = 120.;

/// The body height on screen and whether it scrolls. The action bar is
/// never cut: only the body gives up height, down to `MIN_BODY`.
pub fn body_frame(content: f64, bar: f64, screen: f64) -> (f64, bool) {
    let room = (screen - SCREEN_MARGIN - bar).max(MIN_BODY);
    if content <= room {
        (content, false)
    } else {
        (room, true)
    }
}

/// A button wide enough for its title, within the sheet.
pub fn button_width(title_width: f64) -> f64 {
    (title_width + 36.).clamp(88., WIDTH)
}

/// A button's x position and width in the action bar.
pub type Span = (f64, f64);

/// X positions of the action bar: `leading` buttons from the left edge,
/// `trailing` ones from the right edge, in order. Widths shrink evenly if
/// the row would not fit, so actions stay on one line.
pub fn bar_positions(leading: &[f64], trailing: &[f64]) -> (Vec<Span>, Vec<Span>) {
    let count = (leading.len() + trailing.len()) as f64;
    let gaps = (count - 1.).max(0.) * BUTTON_GAP;
    let total: f64 = leading.iter().chain(trailing).sum::<f64>() + gaps;
    let scale = if total > WIDTH && total > gaps {
        (WIDTH - gaps) / (total - gaps)
    } else {
        1.
    };
    let mut x = INSET;
    let lead = leading
        .iter()
        .map(|w| {
            let w = (w * scale).floor();
            let at = (x, w);
            x += w + BUTTON_GAP;
            at
        })
        .collect();
    let mut right = INSET + WIDTH;
    let mut trail: Vec<Span> = trailing
        .iter()
        .rev()
        .map(|w| {
            let w = (w * scale).floor();
            right -= w;
            let at = (right, w);
            right -= BUTTON_GAP;
            at
        })
        .collect();
    trail.reverse();
    (lead, trail)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn risky_actions_never_answer_return() {
        for intent in [Intent::Grant, Intent::Widen, Intent::Destructive] {
            let k = keys(Some(intent));
            assert_eq!(k.enter, None, "{intent:?}");
            assert_eq!(k.escape, Answer::Safe);
            assert_eq!(k.focus, Some(Answer::Safe));
            for fields in [false, true] {
                let mut sheet = Sheet::new("t").primary("Go", intent);
                if fields {
                    sheet = sheet.field(Field {
                        guide: None,
                        label: "f".into(),
                        kind: FieldKind::Secure,
                        value: String::new(),
                        default: String::new(),
                        placeholder: String::new(),
                    });
                }
                // Without a safe action one is added, and Esc answers it.
                assert_eq!(sheet.safe_title("Cancel").as_deref(), Some("Cancel"));
                assert_eq!(sheet.keys().escape, Answer::Safe);
                assert_eq!(sheet.keys().enter, None);
            }
        }
    }

    #[test]
    fn benign_actions_take_return_and_esc_stays_safe() {
        let k = keys(Some(Intent::Confirm));
        assert_eq!(k.enter, Some(Answer::Primary));
        assert_eq!(k.escape, Answer::Safe);
        assert_eq!(k.focus, None);
        // A notice with only OK has no safe button; Esc still means Safe.
        let ok = Sheet::new("t").primary("OK", Intent::Confirm);
        assert_eq!(ok.safe_title("Cancel"), None);
        assert_eq!(ok.keys().escape, Answer::Safe);
        let close = keys(None);
        assert_eq!((close.enter, close.escape), (None, Answer::Safe));
    }

    #[test]
    fn answers_round_trip_and_unknown_codes_are_safe() {
        for a in Answer::ALL {
            assert_eq!(Answer::from_code(a.code()), a);
        }
        for code in [0, -1, 1000, 3] {
            assert_eq!(Answer::from_code(code), Answer::Safe);
        }
    }

    #[test]
    fn long_bodies_scroll_and_the_bar_stays() {
        assert_eq!(body_frame(300., 80., 900.), (300., false));
        let (h, scrolls) = body_frame(2000., 80., 900.);
        assert!(scrolls);
        assert_eq!(h + 80. + SCREEN_MARGIN, 900.);
        // A tiny screen still keeps a readable body.
        assert_eq!(body_frame(2000., 80., 200.), (MIN_BODY, true));
    }

    #[test]
    fn actions_stay_on_one_line_inside_the_sheet() {
        let (lead, trail) = bar_positions(&[120.], &[100., 140.]);
        assert_eq!(lead, vec![(INSET, 120.)]);
        assert_eq!(trail.last().map(|(x, w)| x + w), Some(INSET + WIDTH));
        assert!(trail[0].0 + trail[0].1 + BUTTON_GAP <= trail[1].0 + 0.01);
        // Titles too long for one line shrink instead of stacking.
        let (lead, trail) = bar_positions(&[300.], &[300., 300.]);
        let all: Vec<_> = lead.iter().chain(&trail).collect();
        assert!(all
            .iter()
            .all(|(x, w)| *x >= INSET && x + w <= INSET + WIDTH + 0.01));
        for pair in all.windows(2) {
            assert!(pair[0].0 + pair[0].1 <= pair[1].0, "{pair:?}");
        }
        assert_eq!(button_width(10.), 88.);
        assert_eq!(button_width(1000.), WIDTH);
    }

    #[test]
    fn builder_keeps_parts_and_drops_empty_details() {
        let s = Sheet::new("t")
            .details("more", Vec::new())
            .note("a")
            .note("")
            .note("b")
            .safe("Cancel")
            .primary("Remove", Intent::Destructive);
        assert!(s.details.is_none());
        assert_eq!(s.note, "a\n\nb");
        assert_eq!(s.keys().enter, None);
        assert_eq!(s.keys().focus, Some(Answer::Safe));
    }
}
