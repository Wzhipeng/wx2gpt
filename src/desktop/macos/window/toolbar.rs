//! The Conversations search and scope. They are created once and only
//! moved, shown or hidden by later renders, so the search field keeps its
//! text, caret, input method state and focus while the list below it is
//! rebuilt. Searching never queries Codex and never changes access or the
//! phone's current chat: it only filters the rows already on screen.

use objc2::rc::Retained;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSSearchField, NSSegmentedControl, NSView, NSWindowOrderingMode,
};
use objc2_foundation::NSString;

use super::layout::Layout;
use super::pages::Scope;
use super::widgets::inputs;
use super::{frame, rect};
use crate::desktop::macos::{ns, tr, Controller};

pub(in crate::desktop::macos) struct Toolbar {
    view: Retained<NSView>,
    search: Retained<NSSearchField>,
    scope: Retained<NSSegmentedControl>,
}

fn scope_title(scope: Scope) -> &'static str {
    match scope {
        Scope::All => "All",
        Scope::Chats => "Chats",
        Scope::Projects => "Projects",
    }
}

impl Controller {
    fn make_toolbar(&self) -> Toolbar {
        let mtm = self.mtm();
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., 400., 36.));
        let search = inputs::search(mtm, rect(0., 0., 200., 30.), tr(FULL_HINT));
        search.setSendsSearchStringImmediately(true);
        unsafe {
            search.setTarget(Some(self.target()));
            search.setAction(Some(sel!(searchConversations:)));
        }
        let titles: Vec<&str> = Scope::ALL.iter().map(|s| tr(scope_title(*s))).collect();
        let scope = inputs::segments(mtm, &titles, tr("Show"));
        unsafe {
            scope.setTarget(Some(self.target()));
            scope.setAction(Some(sel!(scopeConversations:)));
        }
        view.addSubview(&search);
        view.addSubview(&scope);
        Toolbar {
            view,
            search,
            scope,
        }
    }

    /// Shows the toolbar above the page on Conversations, hides it on
    /// other pages, and refreshes the scope titles with the grant counts.
    pub(super) fn place_toolbar(&self, root: &NSView, l: &Layout, shown: bool) {
        if self.ivars().ui.borrow().toolbar.is_none() {
            let toolbar = self.make_toolbar();
            self.ivars().ui.borrow_mut().toolbar = Some(toolbar);
        }
        let ui = self.ivars().ui.borrow();
        let Some(t) = &ui.toolbar else {
            return;
        };
        if unsafe { t.view.superview() }.is_none() {
            root.addSubview_positioned_relativeTo(&t.view, NSWindowOrderingMode::Above, None);
        }
        t.view.setHidden(!shown);
        if !shown {
            return;
        }
        let bar = l.toolbar;
        t.view.setFrame(frame(bar));
        let titles: Vec<String> = Scope::ALL
            .iter()
            .map(|s| format!("{} {}", tr(scope_title(*s)), ui.counts.get(*s)))
            .collect();
        let needed = inputs::retitle_segments(&t.scope, &titles);
        let scope_w = inputs::fill_segments(&t.scope, scope_width(bar.w, needed));
        let search_w = bar.w - scope_w - GAP;
        t.search.setFrame(rect(0., 3., search_w, 30.));
        t.scope.setFrame(rect(bar.w - scope_w, 2., scope_w, 32.));
        t.scope.setSelectedSegment(ui.scope.index());
        // Jade in light and dark alike, after an appearance change too.
        inputs::tint(&t.scope);
        // Localized each time, so a language switch reaches them; the
        // typed text is left alone. A narrow field gets the short hint;
        // the full one is always its spoken name.
        inputs::set_search_hint(&t.search, tr(search_hint(search_w)), tr(FULL_HINT));
        t.search
            .setToolTip(Some(&ns("Filter the list (⌘F). Esc clears.")));
        t.scope.setAccessibilityLabel(Some(&ns("Show")));
        // Never while it is being edited: that would break an input
        // method's composition. The field is the source of the query then.
        let editing = t.search.currentEditor().is_some();
        if !editing && t.search.stringValue().to_string() != ui.query {
            t.search.setStringValue(&NSString::from_str(&ui.query));
        }
    }

    /// Each keystroke filters the list; nothing else changes.
    pub(in crate::desktop::macos) fn search_changed(&self) {
        let typed = {
            let ui = self.ivars().ui.borrow();
            ui.toolbar
                .as_ref()
                .map(|t| t.search.stringValue().to_string())
        };
        let Some(typed) = typed else {
            return;
        };
        if self.ivars().ui.borrow().query == typed {
            return;
        }
        self.ivars().ui.borrow_mut().query = typed;
        self.reset_scroll();
        self.render();
    }

    pub(in crate::desktop::macos) fn scope_changed(&self) {
        let chosen = {
            let ui = self.ivars().ui.borrow();
            ui.toolbar
                .as_ref()
                .map(|t| Scope::at(t.scope.selectedSegment()))
        };
        if let Some(scope) = chosen {
            self.ivars().ui.borrow_mut().scope = scope;
            self.reset_scroll();
            self.render();
        }
    }

    /// ⌘F: opens Conversations and puts the caret in the search field.
    pub(in crate::desktop::macos) fn find(&self) {
        self.select_page(super::PAGE_CONVERSATIONS);
        self.show_window();
        let ui = self.ivars().ui.borrow();
        let window = self.ivars().window.borrow().clone();
        if let (Some(t), Some(window)) = (&ui.toolbar, window) {
            if !t.view.isHidden() {
                window.makeFirstResponder(Some(&t.search));
            }
        }
    }

    /// The recovery for "no matches": an empty search and all grants.
    pub(in crate::desktop::macos) fn clear_search(&self) {
        {
            let mut ui = self.ivars().ui.borrow_mut();
            ui.query.clear();
            ui.scope = Scope::All;
            if let Some(t) = &ui.toolbar {
                t.search.setStringValue(&NSString::from_str(""));
            }
        }
        self.reset_scroll();
        self.render();
        self.find();
    }
}

const FULL_HINT: &str = "Search chats, projects or nicknames";

/// Between the search field and the scope.
const GAP: f64 = 12.;
/// The search field never gets narrower than this.
const SEARCH_MIN: f64 = 150.;

/// The scope's share of a toolbar `bar_w` wide: grows to fit titles that
/// `need` more room (longer English words, larger counts), never at the
/// cost of a usable search field.
fn scope_width(bar_w: f64, need: f64) -> f64 {
    (bar_w * 0.42)
        .clamp(228., 330.)
        .max(need)
        .min(bar_w - GAP - SEARCH_MIN)
        .round()
}

/// The search placeholder that fits a field `width` points wide, in
/// either language.
fn search_hint(width: f64) -> &'static str {
    if width >= 300. {
        FULL_HINT
    } else {
        "Search"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::macos::window::layout::{layout, MIN_SIZE};

    #[test]
    fn the_narrowest_window_uses_the_short_search_hint() {
        let l = layout(MIN_SIZE.0, MIN_SIZE.1);
        let scope_w = scope_width(l.toolbar.w, 189.);
        assert_eq!(search_hint(l.toolbar.w - scope_w - GAP), "Search");
        assert_eq!(search_hint(420.), FULL_HINT);
    }

    #[test]
    fn long_scope_titles_widen_the_scope_but_keep_the_search_usable() {
        let narrow = layout(MIN_SIZE.0, MIN_SIZE.1).toolbar.w;
        // Measured natural widths: Chinese and English at 24 grants.
        assert_eq!(scope_width(narrow, 189.), 228.);
        assert_eq!(scope_width(narrow, 279.), 279., "fits at {narrow} pt");
        assert!(narrow - scope_width(narrow, 400.) - GAP >= SEARCH_MIN);
        let wide = layout(1120., 644.).toolbar.w;
        assert_eq!(scope_width(wide, 279.), 330.);
    }
}
