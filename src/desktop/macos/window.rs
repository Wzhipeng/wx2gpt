//! Main window for pairing, allowed conversations and background preferences.
mod controls;
mod pages;
use controls::*;
pub(super) use controls::{caption, card, paragraph, rect, rule, text, tile};
pub(super) use pages::CopiedButton;

use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSColor, NSImageView, NSSegmentedControl, NSView, NSWindow,
    NSWindowStyleMask,
};
use objc2_foundation::NSString;

use super::{language, ns, readiness::Status, tr, Controller};
use crate::desktop::Profile;
use crate::platform::private_fs;

const WIDTH: f64 = 658.;
const HEIGHT: f64 = 524.;
const BODY: f64 = WIDTH - 56.;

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
            window.setBackgroundColor(Some(&NSColor::windowBackgroundColor()));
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
        let view = NSView::initWithFrame(self.mtm().alloc(), rect(0., 0., WIDTH, HEIGHT));
        let paired = meta.binding.is_some();
        let check = self.core().check.status;
        self.header(&view, status, paired, running);
        self.navigation(&view);
        if unavailable {
            self.problem(
                &view,
                tr("Settings unavailable. Check desktop.json and its permissions."),
            );
        } else {
            match self.ivars().page.get() {
                1 => self.settings_page(&view, meta, login),
                2 => self.dot_page(&view, meta, running),
                3 => self.help_page(&view, check),
                _ if !paired => self.welcome(&view, check),
                _ => self.conversations_page(&view, meta, status),
            }
        }
        symbol(
            &view,
            "menubar.rectangle",
            rect(28., 17., 19., 20.),
            13.,
            &NSColor::secondaryLabelColor(),
        );
        caption(
            &view,
            tr("Close the window to keep running. Reopen from WX in the menu bar."),
            rect(54., 16., 492., 20.),
        );
        caption(
            &view,
            concat!("v", env!("CARGO_PKG_VERSION")),
            rect(580., 16., 56., 20.),
        );
        window.setContentView(Some(&view));
    }

    fn header(&self, view: &NSView, status: &str, paired: bool, running: bool) {
        let icon = NSImageView::new(self.mtm());
        icon.setFrame(rect(21., HEIGHT - 84., 70., 70.));
        icon.setImage(
            NSApplication::sharedApplication(self.mtm())
                .applicationIconImage()
                .as_deref(),
        );
        view.addSubview(&icon);
        text(
            view,
            "wx2gpt",
            rect(102., HEIGHT - 52., 200., 31.),
            24.,
            0.38,
        );
        let tint = match status {
            "Online" => NSColor::systemGreenColor(),
            "Not paired" | "Stopped" => NSColor::secondaryLabelColor(),
            _ => NSColor::systemOrangeColor(),
        };
        symbol(
            view,
            "circle.fill",
            rect(104., HEIGHT - 74., 11., 20.),
            8.,
            &tint,
        );
        let state = format!("{}  ·  {}", tr("WeChat"), tr(status));
        let caption = text(view, &state, rect(120., HEIGHT - 74., 260., 20.), 13., 0.12);
        caption.setTextColor(Some(&NSColor::secondaryLabelColor()));
        self.button(
            view,
            language::switch_title(),
            sel!(toggleLanguage:),
            rect(if paired { 389. } else { 524. }, HEIGHT - 65., 110., 33.),
            self.core().pairing.is_none(),
        );
        if paired {
            let (title, action) = if running {
                ("Stop", sel!(stopWorker:))
            } else {
                ("Start", sel!(startWorker:))
            };
            let button = self.button(
                view,
                title,
                action,
                rect(507., HEIGHT - 65., 128., 33.),
                true,
            );
            if !running {
                button.setKeyEquivalent(&NSString::from_str("\r"));
            }
        }
    }

    fn navigation(&self, view: &NSView) {
        let tabs = NSSegmentedControl::new(self.mtm());
        tabs.setSegmentCount(4);
        for (index, label) in ["Conversations", "Settings", "Dot", "Quick guide"]
            .into_iter()
            .enumerate()
        {
            tabs.setLabel_forSegment(&ns(label), index as isize);
        }
        tabs.setSelectedSegment(self.ivars().page.get());
        tabs.setFrame(rect(25., HEIGHT - 132., BODY + 6., 32.));
        unsafe {
            tabs.setTarget(Some(self.target()));
            tabs.setAction(Some(sel!(changePage:)));
        }
        view.addSubview(&tabs);
    }

    fn problem(&self, view: &NSView, reason: &str) {
        card(view, rect(28., 72., BODY, 296.));
        tile(
            view,
            "exclamationmark.triangle.fill",
            50.,
            305.,
            &NSColor::systemOrangeColor(),
        );
        text(
            view,
            tr("Check this Mac"),
            rect(103., 308., 470., 26.),
            17.,
            0.3,
        );
        paragraph(view, reason, rect(103., 201., 470., 93.));
        self.button(
            view,
            "Check again",
            sel!(checkCodex:),
            rect(97., 117., 148., 34.),
            true,
        );
    }

    fn welcome(&self, view: &NSView, status: Status) {
        text(
            view,
            tr("Connect WeChat to Codex"),
            rect(28., 332., BODY, 35.),
            22.,
            0.36,
        );
        let ready = status == Status::Ready;
        let idle = self.core().pairing.is_none();
        card(view, rect(28., 126., BODY, 195.));
        let accent = if ready {
            NSColor::systemGreenColor()
        } else {
            NSColor::systemOrangeColor()
        };
        tile(
            view,
            if ready {
                "checkmark.circle.fill"
            } else {
                "desktopcomputer"
            },
            48.,
            256.,
            &accent,
        );
        text(
            view,
            tr(status.label()),
            rect(98., 272., 355., 23.),
            15.,
            0.28,
        );
        paragraph(view, tr(status.guidance()), rect(98., 225., 367., 44.));
        self.button(
            view,
            "Check again",
            sel!(checkCodex:),
            rect(479., 256., 134., 33.),
            status != Status::Checking,
        );
        rule(view, rect(97., 222., 508., 1.));
        tile(
            view,
            "qrcode.viewfinder",
            48.,
            155.,
            &NSColor::systemTealColor(),
        );
        text(
            view,
            tr("Pair your own WeChat account"),
            rect(98., 175., 348., 23.),
            15.,
            0.28,
        );
        paragraph(
            view,
            tr("Scan with your phone. New conversations start with read-only access."),
            rect(98., 131., 351., 41.),
        );
        let pair = self.button(
            view,
            if idle { "Pair WeChat…" } else { "Pairing..." },
            sel!(pair:),
            rect(463., 157., 151., 35.),
            idle && ready,
        );
        if idle && ready {
            pair.setKeyEquivalent(&NSString::from_str("\r"));
        }
        if private_fs::home_dir().is_ok_and(|dir| {
            dir.join(".openclaw/openclaw-weixin/accounts.json")
                .is_file()
        }) {
            self.button(
                view,
                "Use Existing Bot…",
                sel!(importBinding:),
                rect(23., 77., 178., 33.),
                idle && ready,
            );
        } else {
            caption(
                view,
                tr("No OpenClaw required. Credentials stay in macOS Keychain."),
                rect(28., 80., BODY, 22.),
            );
        }
    }
}
