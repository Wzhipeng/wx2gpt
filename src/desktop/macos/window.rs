//! Keep the connection in the menu bar when the controls are closed.
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBox, NSBoxType, NSButton, NSColor, NSFont, NSImageView,
    NSScrollView, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

use super::{language, ns, Controller, STATE_OFF, STATE_ON};
use crate::desktop::Profile;
use crate::platform::private_fs;
use crate::redaction;

const WIDTH: f64 = 556.;
const HEIGHT: f64 = 514.;

pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn label(view: &NSView, text: &str, frame: NSRect, size: f64, bold: bool) -> Retained<NSTextField> {
    let field = NSTextField::labelWithString(&ns(text), view.mtm());
    field.setFrame(frame);
    let font = if bold {
        NSFont::boldSystemFontOfSize(size)
    } else {
        NSFont::systemFontOfSize(size)
    };
    field.setFont(Some(&font));
    if !bold {
        field.setTextColor(Some(&NSColor::secondaryLabelColor()));
    }
    view.addSubview(&field);
    field
}

fn rule(view: &NSView, y: f64) {
    let line = NSBox::new(view.mtm());
    line.setBoxType(NSBoxType::Separator);
    line.setFrame(rect(24., y, WIDTH - 48., 1.));
    view.addSubview(&line);
}

impl Controller {
    pub(super) fn show_window(&self) {
        if self.ivars().in_modal.get() {
            return;
        }
        let mtm = self.mtm();
        if self.ivars().window.borrow().is_none() {
            let window = unsafe {
                NSWindow::initWithContentRect_styleMask_backing_defer(
                    mtm.alloc(),
                    rect(0., 0., WIDTH, HEIGHT),
                    NSWindowStyleMask::Titled
                        | NSWindowStyleMask::Closable
                        | NSWindowStyleMask::Miniaturizable,
                    NSBackingStoreType::Buffered,
                    false,
                )
            };
            unsafe { window.setReleasedWhenClosed(false) };
            window.setTitle(&NSString::from_str("wx2gpt"));
            window.center();
            *self.ivars().window.borrow_mut() = Some(window);
        }
        self.refresh_menu(true);
        if let Some(window) = self.ivars().window.borrow().as_ref() {
            window.makeKeyAndOrderFront(None);
        }
        if let Some(pair) = self.ivars().pair_window.borrow().as_ref() {
            pair.makeKeyAndOrderFront(None);
        }
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }

    fn button(
        &self,
        view: &NSView,
        title: &str,
        action: Sel,
        frame: NSRect,
        enabled: bool,
    ) -> Retained<NSButton> {
        let button = unsafe {
            NSButton::buttonWithTitle_target_action(
                &ns(title),
                Some(self.target()),
                Some(action),
                self.mtm(),
            )
        };
        button.setFrame(frame);
        button.setEnabled(enabled);
        view.addSubview(&button);
        button
    }

    fn option(&self, view: &NSView, title: &str, action: Sel, y: f64, on: bool, enabled: bool) {
        let option = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &ns(title),
                Some(self.target()),
                Some(action),
                self.mtm(),
            )
        };
        option.setFrame(rect(23., y, 502., 22.));
        option.setState(if on { STATE_ON } else { STATE_OFF });
        option.setEnabled(enabled);
        view.addSubview(&option);
    }

    // Refresh only when the connection or profile changes, as for the WX menu.
    pub(super) fn refresh_window(
        &self,
        meta: &Profile,
        status: &str,
        login: bool,
        running: bool,
        unavailable: bool,
    ) {
        let Some(window) = self.ivars().window.borrow().clone() else {
            return;
        };
        let mtm = self.mtm();
        let view = NSView::initWithFrame(mtm.alloc(), rect(0., 0., WIDTH, HEIGHT));
        let icon = NSImageView::new(mtm);
        icon.setFrame(rect(20., 434., 64., 64.));
        icon.setImage(
            NSApplication::sharedApplication(mtm)
                .applicationIconImage()
                .as_deref(),
        );
        view.addSubview(&icon);
        let paired = meta.binding.is_some();
        let pairing = self.core().pairing.is_some();
        let loading = self.core().inventory.is_some();
        label(&view, "WeChat", rect(94., 464., 208., 28.), 21., true);
        let state = label(&view, status, rect(94., 435., 184., 29.), 13., false);
        state.setToolTip(Some(&ns(status)));
        if status == "Online" {
            state.setTextColor(Some(&NSColor::systemGreenColor()));
        }
        self.button(
            &view,
            language::switch_title(),
            sel!(toggleLanguage:),
            rect(286., 450., 106., 34.),
            !pairing,
        );
        let (title, action) = if !paired {
            ("Pair WeChat…", sel!(pair:))
        } else if running {
            ("Stop", sel!(stopWorker:))
        } else {
            ("Start", sel!(startWorker:))
        };
        let primary = self.button(
            &view,
            title,
            action,
            rect(398., 450., 139., 34.),
            !pairing && !unavailable,
        );
        if !running && !unavailable {
            primary.setKeyEquivalent(&NSString::from_str("\r"));
        }
        rule(&view, 419.);
        label(
            &view,
            "Codex conversations",
            rect(24., 377., 305., 25.),
            16.,
            true,
        );
        self.button(
            &view,
            if loading {
                "Loading…"
            } else {
                "Add Conversation…"
            },
            sel!(grant:),
            rect(352., 375., 185., 32.),
            paired && !loading,
        );
        label(
            &view,
            "In WeChat, send /projects to list aliases or /leave to return to safe chat.",
            rect(24., 352., 512., 20.),
            12.,
            false,
        );
        if paired {
            self.grants_view(&view, meta, loading);
        } else {
            label(
                &view,
                "Connect your own WeChat account",
                rect(35., 290., 480., 22.),
                14.,
                true,
            );
            label(
                &view,
                "Scan the pairing code with your phone and confirm on this Mac.",
                rect(35., 264., 477., 22.),
                13.,
                false,
            );
            label(
                &view,
                "Your first chat is read-only. Choose which conversations to share.",
                rect(35., 241., 477., 22.),
                13.,
                false,
            );
            if private_fs::home_dir().is_ok_and(|home| {
                home.join(".openclaw/openclaw-weixin/accounts.json")
                    .is_file()
            }) {
                self.button(
                    &view,
                    "Use Existing Bot…",
                    sel!(importBinding:),
                    rect(29., 194., 174., 32.),
                    !pairing && !unavailable,
                );
            }
        }
        rule(&view, 172.);
        label(&view, "Background", rect(24., 134., 250., 24.), 16., true);
        self.option(
            &view,
            "Open wx2gpt at login",
            sel!(toggleLogin:),
            105.,
            login,
            true,
        );
        self.option(
            &view,
            "Connect automatically when wx2gpt opens",
            sel!(toggleAutoStart:),
            79.,
            meta.auto_start,
            paired,
        );
        self.option(
            &view,
            "Keep Mac awake on power adapter",
            sel!(toggleKeepAwake:),
            53.,
            meta.keep_awake,
            !unavailable,
        );
        label(
            &view,
            "Close this window to keep wx2gpt in the WX menu.",
            rect(24., 15., 354., 21.),
            12.,
            false,
        );
        if paired {
            self.button(
                &view,
                "Forget Pairing…",
                sel!(forget:),
                rect(388., 11., 149., 32.),
                true,
            );
        }
        window.setContentView(Some(&view));
    }

    fn grants_view(&self, view: &NSView, meta: &Profile, loading: bool) {
        let grants = meta.active_grants();
        let scroll = NSScrollView::initWithFrame(self.mtm().alloc(), rect(22., 187., 512., 154.));
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        let height = (42. * (grants.len() + 1) as f64).max(154.);
        let rows = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., 490., height));
        label(&rows, "safe", rect(4., height - 30., 144., 22.), 13., true);
        label(
            &rows,
            "Default  ·  Read-only, no tools",
            rect(154., height - 30., 315., 22.),
            13.,
            false,
        );
        for (index, grant) in grants.iter().enumerate() {
            let y = height - (index + 2) as f64 * 42.;
            let command = format!("/use {}", grant.alias);
            let cmd = label(&rows, &command, rect(4., y + 10., 150., 22.), 13., true);
            cmd.setSelectable(true);
            let folder = std::path::Path::new(&grant.cwd)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("/");
            let mode = if grant.allow_text_reply {
                "Filtered replies"
            } else {
                "Status only"
            };
            let id = &grant.thread_id;
            let suffix = id.get(id.len().saturating_sub(6)..).unwrap_or("?");
            let project = format!(
                "{}  ·  {}",
                redaction::terminal_safe(folder, 19),
                redaction::terminal_safe(suffix, 6)
            );
            label(&rows, &project, rect(154., y + 19., 235., 20.), 13., true);
            label(&rows, mode, rect(154., y + 2., 235., 18.), 12., false);
            self.button(
                &rows,
                "Revoke…",
                sel!(removeGrant:),
                rect(387., y + 5., 98., 32.),
                !loading,
            )
            .setTag(index as isize);
        }
        scroll.setDocumentView(Some(&rows));
        scroll
            .contentView()
            .scrollToPoint(NSPoint::new(0., height - 154.));
        view.addSubview(&scroll);
    }
}
