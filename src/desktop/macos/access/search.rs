//! A searchable native choice list for the grant dialogs: a search field,
//! a popup and a one-line result count with recovery when nothing matches.
//! Filtering only narrows the already screened list in memory; it never
//! calls Codex again. The selection is kept by identity across queries, and
//! a query changed after the last update selects nothing.

use objc2::rc::Retained;
use objc2::{sel, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSFont, NSPopUpButton, NSSearchField, NSTextField, NSView,
};
use objc2_foundation::NSString;

use crate::desktop::macos::{localization, ns, window::rect, Controller};

/// One choice: a unique visible label and the text searched.
pub(in crate::desktop::macos) struct Entry {
    pub label: String,
    pub haystack: String,
}

/// Prefer a contiguous phrase match. Fall back to separate keywords only if
/// no entry contains the phrase. Case-insensitive.
pub(in crate::desktop::macos) fn matching(entries: &[Entry], query: &str) -> Vec<usize> {
    let phrase = query.trim().to_lowercase();
    let mut exact = Vec::new();
    let mut keywords = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        let hay = entry.haystack.to_lowercase();
        if hay.contains(&phrase) {
            exact.push(index);
        } else if exact.is_empty() && phrase.split_whitespace().all(|word| hay.contains(word)) {
            keywords.push(index);
        }
    }
    if exact.is_empty() {
        keywords
    } else {
        exact
    }
}

fn count_text(shown: usize, total: usize) -> String {
    match (shown, localization::english()) {
        (0, true) => format!("No matches. Clear the search to see all {total}."),
        (0, false) => format!("没有匹配项。清除搜索可查看全部 {total} 项。"),
        (n, true) if n == total => format!("{total} available"),
        (n, false) if n == total => format!("共 {total} 项"),
        (n, true) => format!("Showing {n} of {total}"),
        (n, false) => format!("显示 {n} / {total} 项"),
    }
}

pub(in crate::desktop::macos) struct Picker {
    entries: Vec<Entry>,
    visible: Vec<usize>,
    query: String,
    popup: Retained<NSPopUpButton>,
    search: Retained<NSSearchField>,
    count: Retained<NSTextField>,
    review: Retained<NSButton>,
}

impl Picker {
    /// Re-filters after each keystroke and keeps the current choice if it
    /// still matches.
    pub(in crate::desktop::macos) fn update(&mut self) {
        let keep = self.current();
        self.query = self.search.stringValue().to_string();
        self.visible = matching(&self.entries, &self.query);
        self.popup.removeAllItems();
        for &index in &self.visible {
            self.popup
                .addItemWithTitle(&NSString::from_str(&self.entries[index].label));
        }
        let found = !self.visible.is_empty();
        if found {
            if let Some(pos) = keep.and_then(|k| self.visible.iter().position(|&i| i == k)) {
                self.popup.selectItemAtIndex(pos as isize);
            }
        } else {
            self.popup.addItemWithTitle(&ns("No matches"));
        }
        self.count.setStringValue(&NSString::from_str(&count_text(
            self.visible.len(),
            self.entries.len(),
        )));
        self.popup.setEnabled(found);
        self.review.setEnabled(found);
    }

    fn current(&self) -> Option<usize> {
        let index = usize::try_from(self.popup.indexOfSelectedItem()).ok()?;
        self.visible.get(index).copied()
    }

    /// The chosen entry, or `None` if the query changed after the last update.
    pub(in crate::desktop::macos) fn selected(&self) -> Option<usize> {
        if self.search.stringValue().to_string() != self.query {
            return None;
        }
        self.current()
    }
}

impl Controller {
    /// Adds the search field, popup and count to `view` (460 pt wide) from
    /// `top` down, and installs the picker for the filter action. Returns the
    /// y below the count line.
    pub(in crate::desktop::macos) fn install_picker(
        &self,
        view: &NSView,
        top: f64,
        entries: Vec<Entry>,
        placeholder: &str,
        review: Retained<NSButton>,
    ) -> f64 {
        let mtm = self.mtm();
        let search = NSSearchField::initWithFrame(mtm.alloc(), rect(0., top - 26., 460., 26.));
        search.setPlaceholderString(Some(&ns(placeholder)));
        search.setAccessibilityLabel(Some(&ns(placeholder)));
        search.setSendsWholeSearchString(false);
        search.setSendsSearchStringImmediately(true);
        unsafe {
            search.setTarget(Some(self.target()));
            search.setAction(Some(sel!(filterConversations:)));
        }
        let popup = NSPopUpButton::initWithFrame_pullsDown(
            mtm.alloc(),
            rect(-3., top - 62., 466., 28.),
            false,
        );
        let count = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        count.setFrame(rect(0., top - 84., 460., 16.));
        count.setFont(Some(&NSFont::systemFontOfSize(11.)));
        count.setTextColor(Some(&NSColor::secondaryLabelColor()));
        view.addSubview(&search);
        view.addSubview(&popup);
        view.addSubview(&count);
        let mut picker = Picker {
            entries,
            visible: Vec::new(),
            query: String::new(),
            popup,
            search,
            count,
            review,
        };
        picker.update();
        *self.ivars_picker() = Some(picker);
        top - 92.
    }

    fn ivars_picker(&self) -> std::cell::RefMut<'_, Option<Picker>> {
        use objc2::DefinedClass;
        self.ivars().picker.borrow_mut()
    }

    /// Removes the picker after its dialog closed and returns the choice.
    pub(in crate::desktop::macos) fn take_picker_choice(&self) -> Option<usize> {
        self.ivars_picker().take()?.selected()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, hay: &str) -> Entry {
        Entry {
            label: label.into(),
            haystack: hay.into(),
        }
    }

    #[test]
    fn filter_combines_terms_case_insensitively() {
        let list = vec![entry(
            "1 · app · Review usage",
            "app review usage /work/sample/app",
        )];
        assert_eq!(matching(&list, "SAMPLE review"), [0]);
        assert!(matching(&list, "review billing").is_empty());
        assert_eq!(matching(&list, ""), [0]);
        assert_eq!(matching(&list, "  "), [0]);
    }

    #[test]
    fn a_phrase_match_wins_over_scattered_letters() {
        let list = ["B", "A"].map(|l| {
            entry(
                &format!("app · Test {l}"),
                &format!("app test {l} /work/sample/app"),
            )
        });
        assert_eq!(matching(&list, "test A"), [1]);
        assert_eq!(matching(&list, "TEST"), [0, 1]);
        let han = vec![entry("1 · 备份脚本", "备份脚本"), entry("2 · 网站", "网站")];
        assert_eq!(matching(&han, "备份"), [0]);
    }

    #[test]
    fn counts_explain_empty_results() {
        assert!(count_text(0, 5).contains('5'));
        assert!(count_text(2, 5).contains('2'));
    }
}
