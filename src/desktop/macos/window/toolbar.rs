//! The Conversations search and scope. They are created once and only
//! moved, shown or hidden by later renders, so the search field keeps its
//! text, caret, input method state and focus while the list below it is
//! rebuilt. Searching never queries Codex and never changes access or the
//! phone's current chat: it only filters the rows already on screen.

use objc2::rc::Retained;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSControlSize, NSSearchField, NSSegmentDistribution, NSSegmentSwitchTracking,
    NSSegmentedControl, NSView, NSWindowOrderingMode,
};
use objc2_foundation::{NSArray, NSString};

use super::layout::Layout;
use super::pages::Scope;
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
        let search = NSSearchField::initWithFrame(mtm.alloc(), rect(0., 0., 200., 30.));
        search.setControlSize(NSControlSize::Large);
        search.setSendsWholeSearchString(false);
        search.setSendsSearchStringImmediately(true);
        unsafe {
            search.setTarget(Some(self.target()));
            search.setAction(Some(sel!(searchConversations:)));
        }
        let labels: Vec<Retained<NSString>> =
            Scope::ALL.iter().map(|s| ns(scope_title(*s))).collect();
        let scope = unsafe {
            NSSegmentedControl::segmentedControlWithLabels_trackingMode_target_action(
                &NSArray::from_retained_slice(&labels),
                NSSegmentSwitchTracking::SelectOne,
                Some(self.target()),
                Some(sel!(scopeConversations:)),
                mtm,
            )
        };
        scope.setControlSize(NSControlSize::Large);
        scope.setSegmentDistribution(NSSegmentDistribution::FillEqually);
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
        let scope_w = (bar.w * 0.42).clamp(228., 330.).round();
        t.search.setFrame(rect(0., 3., bar.w - scope_w - 12., 30.));
        t.scope.setFrame(rect(bar.w - scope_w, 2., scope_w, 32.));
        for scope in Scope::ALL {
            let title = format!("{} {}", tr(scope_title(scope)), ui.counts.get(scope));
            t.scope
                .setLabel_forSegment(&NSString::from_str(&title), scope.index());
        }
        t.scope.setSelectedSegment(ui.scope.index());
        // Localized each time, so a language switch reaches them; the
        // typed text is left alone.
        let placeholder = ns("Search chats, projects or nicknames");
        t.search.setPlaceholderString(Some(&placeholder));
        t.search.setAccessibilityLabel(Some(&placeholder));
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
