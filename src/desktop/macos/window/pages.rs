use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSColor, NSFont, NSPasteboard, NSPasteboardTypeString, NSScrollView,
    NSSwitch, NSView,
};
use objc2_foundation::NSPoint;
use std::path::Path;

use super::{controls::*, ns, tr, Controller, Profile, Status, BODY};
use crate::redaction;

pub(in crate::desktop::macos) struct CopiedButton {
    button: Retained<NSButton>,
    title: Retained<objc2_foundation::NSString>,
    at: std::time::Instant,
}

impl Controller {
    pub(in crate::desktop::macos) fn restore_copy_button(&self, force: bool) {
        let mut last = self.ivars().copied.borrow_mut();
        if let Some(copy) = last.take_if(|copy| force || copy.at.elapsed().as_secs() >= 2) {
            copy.button.setTitle(&copy.title);
            copy.button.setEnabled(true);
        }
    }

    pub(super) fn conversations_page(&self, view: &NSView, meta: &Profile, status: &str) {
        let core = self.core();
        let loading = core.inventory.is_some();
        let ready = core.check.status == Status::Ready;
        let grants = meta.active_grants();
        let project_grants = meta.active_project_grants();
        let loading = loading || core.project_catalog.is_some();
        text(
            view,
            tr("Codex conversations"),
            rect(28., 336., 363., 29.),
            19.,
            0.34,
        );
        let add = self.button(
            view,
            if loading {
                "Loading…"
            } else {
                "Add Conversation…"
            },
            sel!(grant:),
            rect(451., 333., 184., 35.),
            ready && !loading,
        );
        if ready && !loading && status == "Online" {
            add.setKeyEquivalent(&ns("\r"));
        }
        if ready {
            self.button(
                view,
                "Share Project…",
                sel!(grantProject:),
                rect(300., 333., 146., 35.),
                !loading,
            );
        }
        let help = match status {
            "Offline (retrying)" => "Check the network. wx2gpt will reconnect automatically.",
            "WeChat binding revoked" => {
                "Your binding expired. Forget it in Settings, then pair again."
            }
            "Waiting for Keychain" => "Check for a macOS prompt for wx2gpt. Enter your password only in the system dialog.",
            "Keychain unavailable" => "Unlock your login keychain and retry. If the token was removed, pair again in Settings.",
            "Connection locked" => "Quit any other gateway using this bot and check the desktop folder permissions.",
            "Folder unavailable" => "Restore the original project folder, or revoke its conversation here before restarting.",
            "Stopped after an error" => {
                "Check Keychain, project folders and other bot connections. Then start again."
            }
            "Starting..." => "Waiting for WeChat. The first connection may take up to 45 seconds.",
            "Stopped" => "Choose Start, then send /menu in WeChat.",
            _ if !ready => core.check.status.guidance(),
            _ if grants.is_empty() => {
                "Send menu to ClawBot for the numbered menu, or /ask safe Reply OK to test."
            }
            _ => "Send menu in WeChat to choose a chat. Click a command to copy a shortcut.",
        };
        paragraph(view, tr(help), rect(29., 291., BODY, 40.));
        card(view, rect(28., 62., BODY, 238.));
        let scroll =
            NSScrollView::initWithFrame(self.mtm().alloc(), rect(32., 68., BODY - 8., 226.));
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setDrawsBackground(false);
        let height = (74. * (grants.len() + project_grants.len() + 1) as f64).max(226.);
        let rows = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., BODY - 26., height));
        let y = height - 74.;
        tile(
            &rows,
            "lock.shield.fill",
            15.,
            y + 19.,
            &NSColor::systemTealColor(),
        );
        text(
            &rows,
            tr("Safe chat"),
            rect(65., y + 37., 235., 22.),
            15.,
            0.28,
        );
        caption(
            &rows,
            tr("Default  ·  Read-only, no tools"),
            rect(65., y + 14., 240., 20.),
        );
        self.command(&rows, "/use safe", y + 20.);
        if grants.is_empty() && project_grants.is_empty() {
            rule(&rows, rect(15., y, BODY - 57., 1.));
            text(
                &rows,
                tr("No shared conversations yet"),
                rect(65., y - 61., 444., 24.),
                14.,
                0.25,
            );
            paragraph(
                &rows,
                tr("Use Add Conversation to share one Codex chat. All other conversations stay private."),
                rect(65., y - 113., 460., 48.),
            );
        }
        for (index, grant) in grants.iter().enumerate() {
            let y = height - 74. * (index + 2) as f64;
            rule(&rows, rect(65., y + 74., BODY - 104., 1.));
            tile(
                &rows,
                "folder.fill",
                15.,
                y + 19.,
                &NSColor::systemBlueColor(),
            );
            let folder = Path::new(&grant.cwd)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("/");
            let mode = if grant.allow_text_reply {
                "Filtered replies"
            } else {
                "Status only"
            };
            let title = core
                .check
                .titles
                .get(&grant.thread_id)
                .unwrap_or(&grant.alias);
            text(&rows, title, rect(65., y + 37., 240., 23.), 15., 0.28);
            caption(
                &rows,
                &format!("{}  ·  {}", redaction::terminal_safe(folder, 17), tr(mode)),
                rect(65., y + 14., 240., 20.),
            );
            self.command(&rows, &format!("/use {}", grant.alias), y + 20.);
            let remove = self.button(
                &rows,
                "Revoke…",
                sel!(removeGrant:),
                rect(491., y + 20., 88., 33.),
                !loading,
            );
            remove.setTag(index as isize);
            remove.setAccessibilityLabel(Some(&ns(&format!("{} {}", tr("Revoke"), grant.alias))));
        }
        for (index, grant) in project_grants.iter().enumerate() {
            let y = height - 74. * (grants.len() + index + 2) as f64;
            rule(&rows, rect(65., y + 74., BODY - 104., 1.));
            tile(
                &rows,
                "square.stack.3d.up.fill",
                15.,
                y + 19.,
                &NSColor::systemIndigoColor(),
            );
            let mode = if grant.allow_text_reply {
                "Filtered replies"
            } else {
                "Status only"
            };
            text(&rows, &grant.name, rect(65., y + 37., 240., 23.), 15., 0.28);
            caption(
                &rows,
                &format!("{}  ·  {}", tr("Project, incl. future chats"), tr(mode)),
                rect(65., y + 14., 240., 20.),
            );
            self.command(&rows, &format!("/use {}", grant.alias), y + 20.);
            let remove = self.button(
                &rows,
                "Revoke…",
                sel!(removeGrant:),
                rect(491., y + 20., 88., 33.),
                !loading,
            );
            remove.setTag(super::super::projects::PROJECT_TAG + index as isize);
            remove.setAccessibilityLabel(Some(&ns(&format!("{} {}", tr("Revoke"), grant.alias))));
        }
        scroll.setDocumentView(Some(&rows));
        scroll
            .contentView()
            .scrollToPoint(NSPoint::new(0., height - 226.));
        view.addSubview(&scroll);
        if !ready && core.check.status != Status::Checking {
            self.button(
                view,
                "Check again",
                sel!(checkCodex:),
                rect(315., 334., 131., 33.),
                true,
            );
        }
    }

    fn command(&self, view: &NSView, value: &str, y: f64) {
        let button = self.button(
            view,
            value,
            sel!(copyCommand:),
            rect(310., y, 175., 33.),
            true,
        );
        button.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(11.5, 0.12)));
        button.setToolTip(Some(&ns("Copy command")));
    }

    pub(in crate::desktop::macos) fn copy_command(&self, button: &NSButton) {
        let command = button.title();
        let value = command.to_string();
        if !value.starts_with('/') && value != "菜单" {
            return;
        }
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        if board.setString_forType(&command, unsafe { NSPasteboardTypeString }) {
            button.setTitle(&ns("Copied"));
            button.setEnabled(false);
            self.restore_copy_button(true);
            *self.ivars().copied.borrow_mut() = Some(CopiedButton {
                button: button.retain(),
                title: command,
                at: std::time::Instant::now(),
            });
        }
    }

    fn switch(
        &self,
        view: &NSView,
        y: f64,
        title: &str,
        action: Sel,
        enabled: bool,
        checked: bool,
    ) {
        let toggle = NSSwitch::initWithFrame(self.mtm().alloc(), rect(552., y, 49., 27.));
        toggle.setState(isize::from(checked));
        toggle.setEnabled(enabled);
        toggle.setAccessibilityLabel(Some(&ns(title)));
        unsafe {
            toggle.setTarget(Some(self.target()));
            toggle.setAction(Some(action));
        }
        view.addSubview(&toggle);
    }

    pub(super) fn settings_page(&self, view: &NSView, profile: &Profile, login: bool) {
        text(
            view,
            tr("Background"),
            rect(28., 336., 370., 28.),
            19.,
            0.34,
        );
        let paired = profile.binding.is_some();
        self.button(
            view,
            "Conversation Timing…",
            sel!(editTiming:),
            rect(435., 333., 200., 33.),
            true,
        );
        card(view, rect(28., 82., BODY, 240.));
        for (index, (icon, title, hint, action, on, enabled)) in [
            (
                "person.crop.circle",
                "Open wx2gpt at login",
                "Launch the app when you sign in to your Mac.",
                sel!(toggleLogin:),
                login,
                true,
            ),
            (
                "bolt.fill",
                "Connect automatically when wx2gpt opens",
                "Pair first. Enable both switches to connect after login.",
                sel!(toggleAutoStart:),
                profile.auto_start,
                paired,
            ),
            (
                "powerplug.fill",
                "Keep Mac awake on power adapter",
                "Allows display sleep and locking. Leave the lid open.",
                sel!(toggleKeepAwake:),
                profile.keep_awake,
                true,
            ),
            (
                "character.bubble",
                "WeChat replies in English",
                "Off: menus and replies on the phone use Simplified Chinese.",
                sel!(togglePhoneLanguage:),
                profile.phone_english,
                true,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 262. - 58. * index as f64;
            tile(view, icon, 46., y + 17., &NSColor::systemTealColor());
            text(view, tr(title), rect(97., y + 34., 441., 21.), 14., 0.26);
            caption(view, tr(hint), rect(97., y + 12., 447., 19.));
            self.switch(view, y + 22., title, action, enabled, on);
            if index < 3 {
                rule(view, rect(95., y, 513., 1.));
            }
        }
        if paired {
            caption(
                view,
                tr("Forgetting removes this pairing and all conversation grants."),
                rect(29., 50., 420., 20.),
            );
            self.button(
                view,
                "Forget Pairing…",
                sel!(forget:),
                rect(468., 44., 167., 33.),
                true,
            );
        }
    }

    pub(super) fn help_page(&self, view: &NSView, status: Status) {
        text(
            view,
            tr(status.label()),
            rect(28., 338., 370., 26.),
            18.,
            0.32,
        );
        paragraph(view, tr(status.guidance()), rect(29., 293., 431., 43.));
        self.button(
            view,
            "Check again",
            sel!(checkCodex:),
            rect(469., 329., 166., 34.),
            status != Status::Checking,
        );
        card(view, rect(28., 62., BODY, 218.));
        for (i, (command, meaning)) in [
            (
                if super::super::language::english() {
                    "/menu"
                } else {
                    "菜单"
                },
                "Open the numbered menu: projects, conversations and New. /projects is the short list.",
            ),
            ("/ask safe Reply OK", "Test a read-only answer from Codex."),
            ("/status", "Check for a pending request."),
            ("/leave", "Return to read-only chat."),
        ]
        .iter()
        .enumerate()
        {
            let y = 225. - 54. * i as f64;
            if i != 0 {
                rule(view, rect(47., y + 54., BODY - 38., 1.));
            }
            let copy = self.button(
                view,
                command,
                sel!(copyCommand:),
                rect(42., y + 10., 187., 33.),
                true,
            );
            copy.setFont(Some(&NSFont::monospacedSystemFontOfSize_weight(12., 0.12)));
            copy.setToolTip(Some(&ns("Copy command")));
            text(view, tr(meaning), rect(242., y + 15., 366., 21.), 13., 0.);
        }
    }
}
