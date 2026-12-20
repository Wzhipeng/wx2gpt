//! Pairing state machine and owner confirmation dialogs.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use objc2::AnyThread;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertStyle, NSApplication, NSBackingStoreType, NSButton, NSImage, NSImageScaling,
    NSImageView, NSSecureTextField, NSTextField, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize};

use crate::codex;
use crate::desktop::Keychain;
use crate::platform::{self, lock};
use crate::wechat::pairing::{self, Confirmed, Pairing, Status};

use super::{ns, qr_image, Controller, FIRST_BUTTON};

pub(super) const PAIR_WARNING: &str = "The WeChat account that scanned the code will be able to send messages to Codex on this Mac.\n\n\
By default it can only talk to a new read-only \"safe\" assistant that has no tools. \
Existing Codex conversations are reachable only after you grant them here, one by one.\n\n\
Only pair your own WeChat account. You can forget the pairing at any time from the menu.";

#[derive(Clone)]
enum PairingPhase {
    Starting,
    Showing(String),
    Scanned,
    NeedCode,
    CodeRequested,
    Confirmed(Confirmed),
    Failed(&'static str),
    Expired,
    Done,
}

pub(super) struct PairingState {
    phase: PairingPhase,
    verify_code: Option<String>,
    cancel: bool,
}

fn pairing_thread(shared: Arc<Mutex<PairingState>>) {
    let set = |p: PairingPhase| lock(&shared).phase = p;
    let client = match Pairing::new() {
        Ok(c) => c,
        Err(e) => return set(PairingPhase::Failed(e)),
    };
    let qr = match client.start() {
        Ok(q) => q,
        Err(e) => return set(PairingPhase::Failed(e)),
    };
    set(PairingPhase::Showing(qr.content.clone()));
    let created = std::time::SystemTime::now();
    let fresh = || created.elapsed().is_ok_and(|age| age < pairing::QR_TTL);
    let mut code: Option<String> = None;
    let mut backoff = Duration::from_secs(1);
    while fresh() {
        if lock(&shared).cancel {
            return;
        }
        let status = client.status(&qr.qrcode, code.take().as_deref());
        if !fresh() {
            return set(PairingPhase::Expired);
        }
        match status {
            Ok(Status::Wait) => {}
            Ok(Status::Scanned) => set(PairingPhase::Scanned),
            Ok(Status::NeedVerifyCode) => {
                set(PairingPhase::NeedCode);
                loop {
                    thread::sleep(Duration::from_millis(200));
                    let mut s = lock(&shared);
                    if s.cancel {
                        return;
                    }
                    if !fresh() {
                        s.phase = PairingPhase::Expired;
                        return;
                    }
                    if let Some(c) = s.verify_code.take() {
                        code = Some(c);
                        s.phase = PairingPhase::Scanned;
                        break;
                    }
                }
            }
            Ok(Status::VerifyBlocked) => {
                return set(PairingPhase::Failed(
                    "Verification is blocked for now. Try again later.",
                ))
            }
            Ok(Status::Expired) => return set(PairingPhase::Expired),
            Ok(Status::Redirected) => {
                return set(PairingPhase::Failed(
                    "WeChat asked for a redirect, which wx2gpt does not follow.",
                ))
            }
            Ok(Status::Confirmed(c)) => return set(PairingPhase::Confirmed(c)),
            Err("could not reach WeChat") => {
                thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(10));
                continue;
            }
            Err(e) => return set(PairingPhase::Failed(e)),
        }
        backoff = Duration::from_secs(1);
    }
    set(PairingPhase::Expired);
}

impl Controller {
    pub(super) fn import_binding(&self) {
        if self.meta().binding.is_some() || self.core().pairing.is_some() {
            return;
        }
        if !Path::new(codex::CODEX_BIN).is_file() {
            self.alert(
                "Codex is missing",
                "Install ChatGPT in Applications and sign in to Codex before connecting.",
                false,
            );
            return;
        }
        if !self.alert(
            "Use your existing WeChat bot?",
            "Stop the old gateway first. This copies the single local OpenClaw bot token into macOS Keychain. The original files stay on this Mac. No project permissions are copied. Only continue if this is your own account.",
            true,
        ) {
            return;
        }
        let result = crate::wechat::load_account().and_then(|account| {
            let tag = crate::wechat::checkpoint::account_tag(&account.bot);
            let _lock = crate::platform::private_fs::BindingLock::acquire(&tag)?;
            self.core()
                .desktop
                .save_binding(&Keychain, &account.into_pairing(), platform::now_ms())
        });
        match result {
            Ok(()) => self.start_worker(),
            Err(e) => {
                self.alert("Could not use this bot", e, false);
            }
        }
        self.refresh_menu(true);
    }

    pub(super) fn begin_pairing(&self) {
        if self.meta().binding.is_some() || self.core().pairing.is_some() {
            return;
        }
        if !Path::new(codex::CODEX_BIN).is_file() {
            self.alert("Codex is missing", "Install the ChatGPT desktop app in Applications and sign in to Codex. Then choose Pair WeChat from the WX menu.", false);
            return;
        }
        let shared = Arc::new(Mutex::new(PairingState {
            phase: PairingPhase::Starting,
            verify_code: None,
            cancel: false,
        }));
        self.core_mut().pairing = Some(shared.clone());
        thread::spawn(move || pairing_thread(shared));
        self.show_pair_window();
        self.refresh_menu(true);
    }

    fn show_pair_window(&self) {
        let mtm = self.mtm();
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(360.0, 460.0));
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                rect,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&ns("wx2gpt · Pair WeChat"));
        let image = NSImageView::new(mtm);
        image.setFrame(NSRect::new(
            NSPoint::new(40.0, 150.0),
            NSSize::new(280.0, 280.0),
        ));
        image.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
        let label = NSTextField::wrappingLabelWithString(&ns("Contacting WeChat..."), mtm);
        label.setFrame(NSRect::new(
            NSPoint::new(20.0, 56.0),
            NSSize::new(320.0, 84.0),
        ));
        let cancel = unsafe {
            NSButton::buttonWithTitle_target_action(
                &ns("Cancel"),
                Some(self.target()),
                Some(sel!(cancelPairing:)),
                mtm,
            )
        };
        cancel.setFrame(NSRect::new(
            NSPoint::new(130.0, 14.0),
            NSSize::new(100.0, 32.0),
        ));
        if let Some(view) = window.contentView() {
            view.addSubview(&image);
            view.addSubview(&label);
            view.addSubview(&cancel);
        }
        window.center();
        window.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        *self.ivars().pair_window.borrow_mut() = Some(window);
        *self.ivars().pair_image.borrow_mut() = Some(image);
        *self.ivars().pair_label.borrow_mut() = Some(label);
        *self.ivars().shown_qr.borrow_mut() = None;
    }

    pub(super) fn end_pairing(&self) {
        if let Some(shared) = self.core_mut().pairing.take() {
            lock(&shared).cancel = true;
        }
        if let Some(w) = self.ivars().pair_window.borrow_mut().take() {
            w.close();
        }
        *self.ivars().pair_image.borrow_mut() = None;
        *self.ivars().pair_label.borrow_mut() = None;
        *self.ivars().shown_qr.borrow_mut() = None;
        self.refresh_menu(true);
    }

    fn set_pair_label(&self, text: &str) {
        if let Some(l) = self.ivars().pair_label.borrow().as_ref() {
            l.setStringValue(&ns(text));
        }
    }

    fn show_qr(&self, content: &str) {
        if self.ivars().shown_qr.borrow().as_deref() == Some(content) {
            return;
        }
        let Some(bmp) = qr_image::qr_bmp(content, 8) else {
            self.set_pair_label("Could not draw the QR code.");
            return;
        };
        let data = NSData::with_bytes(&bmp);
        let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) else {
            self.set_pair_label("Could not draw the QR code.");
            return;
        };
        if let Some(v) = self.ivars().pair_image.borrow().as_ref() {
            v.setImage(Some(&img));
        }
        *self.ivars().shown_qr.borrow_mut() = Some(content.to_owned());
    }

    pub(super) fn poll_pairing(&self) {
        let Some(shared) = self.core().pairing.clone() else {
            return;
        };
        let closed = self
            .ivars()
            .pair_window
            .borrow()
            .as_ref()
            .is_none_or(|w| !w.isVisible());
        if closed {
            self.end_pairing();
            return;
        }
        let phase = lock(&shared).phase.clone();
        if matches!(phase, PairingPhase::Expired | PairingPhase::Failed(_)) {
            if let Some(view) = self.ivars().pair_image.borrow().as_ref() {
                view.setImage(None);
            }
            *self.ivars().shown_qr.borrow_mut() = None;
        }
        match phase {
            PairingPhase::Starting => self.set_pair_label("Contacting WeChat..."),
            PairingPhase::Showing(content) => {
                self.show_qr(&content);
                self.set_pair_label("Scan this code with WeChat on your phone, then confirm there. The code expires in 5 minutes.");
            }
            PairingPhase::Scanned => self.set_pair_label("Scanned. Confirm on your phone..."),
            PairingPhase::CodeRequested => self.set_pair_label("Checking the verification code..."),
            PairingPhase::NeedCode => {
                lock(&shared).phase = PairingPhase::CodeRequested;
                match self.ask_verify_code() {
                    Some(code) => lock(&shared).verify_code = Some(code),
                    None => self.end_pairing(),
                }
            }
            PairingPhase::Confirmed(c) => {
                lock(&shared).phase = PairingPhase::Done;
                self.end_pairing();
                self.confirm_and_save(c);
            }
            PairingPhase::Failed(msg) => self.set_pair_label(msg),
            PairingPhase::Expired => self.set_pair_label(
                "The code expired. Close this window and choose Pair WeChat again.",
            ),
            PairingPhase::Done => {}
        }
    }

    fn ask_verify_code(&self) -> Option<String> {
        let mtm = self.mtm();
        loop {
            let a = NSAlert::new(mtm);
            a.setMessageText(&ns("Verification code"));
            a.setInformativeText(&ns(
                "Enter the verification code shown in WeChat on your phone.",
            ));
            a.addButtonWithTitle(&ns("Continue"));
            a.addButtonWithTitle(&ns("Cancel"));
            let field = NSSecureTextField::new(mtm);
            field.setFrame(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(220.0, 24.0),
            ));
            a.setAccessoryView(Some(&field));
            if self.run_modal(&a) != FIRST_BUTTON {
                return None;
            }
            let code = field.stringValue().to_string().trim().to_owned();
            if pairing::verify_code_ok(&code) {
                return Some(code);
            }
            self.alert(
                "Invalid code",
                "Use the 4-16 letters or digits shown in WeChat.",
                false,
            );
        }
    }

    fn confirm_and_save(&self, c: Confirmed) {
        let mtm = self.mtm();
        let a = NSAlert::new(mtm);
        a.setAlertStyle(NSAlertStyle::Critical);
        a.setMessageText(&ns("Pair this WeChat account with wx2gpt?"));
        a.setInformativeText(&ns(PAIR_WARNING));
        a.addButtonWithTitle(&ns("Pair"));
        a.addButtonWithTitle(&ns("Discard"));
        if self.run_modal(&a) != FIRST_BUTTON {
            return;
        }
        let saved = self
            .core()
            .desktop
            .save_binding(&Keychain, &c, platform::now_ms());
        drop(c);
        match saved {
            Ok(()) => {
                self.start_worker();
                let welcome = NSAlert::new(mtm);
                welcome.setMessageText(&ns("WeChat paired"));
                welcome.setInformativeText(&ns(
                    "Once online, send a message to ClawBot for read-only chat. You can add a conversation now or later in the wx2gpt window."
                ));
                welcome.addButtonWithTitle(&ns("Done"));
                welcome.addButtonWithTitle(&ns("Add Conversation"));
                if self.run_modal(&welcome) == FIRST_BUTTON + 1 {
                    self.begin_grant();
                }
            }
            Err(e) => {
                self.alert("Pairing not saved", e, false);
            }
        }
    }

    pub(super) fn forget(&self) {
        if !self.alert(
            "Forget the WeChat pairing?",
            "This stops wx2gpt, deletes the bot token from the Keychain, and removes all project grants and message state. You will need to scan again to use wx2gpt.",
            true,
        ) {
            return;
        }
        self.stop_worker();
        self.core_mut().inventory = None;
        let r = self.core().desktop.forget(&Keychain);
        self.report(r);
        self.core_mut().notice = None;
        self.refresh_menu(true);
    }
}
