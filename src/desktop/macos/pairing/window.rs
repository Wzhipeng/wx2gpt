//! Pairing state machine, the pairing window and the owner's confirmations.
//! The window shows the code, every failure with its retry, and the result:
//! a saved pairing is reported in the same window, with the next step.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use objc2::AnyThread;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSApplication, NSBackingStoreType, NSColor, NSImage, NSImageScaling,
    NSImageSymbolConfiguration, NSImageView, NSTextAlignment, NSWindow, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::NSData;

use crate::codex;
use crate::desktop::Keychain;
use crate::platform::{self, lock};
use crate::wechat::pairing::{self, Confirmed, Pairing, Status};

use crate::desktop::macos::localization::say;
use crate::desktop::macos::sheet::{Answer, Field, Intent, Invalid, Sheet, Tone};
use crate::desktop::macos::window::style::{self, Type};
use crate::desktop::macos::window::widgets::{label, surface, wrapping, Fill, Kind, Surface};
use crate::desktop::macos::{ns, pairing::qr_image, tr, window, window::rect, Controller};

/// Pairing size of the window.
const WINDOW: (f64, f64) = (400., 520.);

#[derive(Clone)]
enum PairingPhase {
    Starting,
    Showing(String),
    Scanned,
    NetworkDelay,
    NeedCode,
    CodeRequested,
    Confirmed(Confirmed),
    Failed(&'static str),
    Expired,
    Done,
}

pub(in crate::desktop::macos) struct PairingState {
    phase: PairingPhase,
    verify_code: Option<String>,
    cancel: bool,
}

fn placeholder(image: &NSImageView, name: &str, color: &NSColor) {
    let icon = NSImage::imageWithSystemSymbolName_accessibilityDescription(&ns(name), None);
    image.setImageScaling(NSImageScaling::ScaleNone);
    image.setSymbolConfiguration(Some(
        &NSImageSymbolConfiguration::configurationWithPointSize_weight(52., 0.18),
    ));
    image.setContentTintColor(Some(color));
    image.setImage(icon.as_deref());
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
            Ok(Status::Wait) => {
                if matches!(lock(&shared).phase, PairingPhase::NetworkDelay) {
                    set(PairingPhase::Showing(qr.content.clone()));
                }
            }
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
                set(PairingPhase::NetworkDelay);
                thread::sleep(backoff);
                backoff = (backoff * 2).min(Duration::from_secs(10));
                continue;
            }
            Err(e) => return set(PairingPhase::Failed(e)),
        }
        backoff = Duration::from_secs(1);
        // Some servers return a wait state immediately instead of long-polling.
        thread::sleep(Duration::from_millis(600));
    }
    set(PairingPhase::Expired);
}

impl Controller {
    /// Without Codex there is nothing to pair for: the welcome page shows
    /// what is missing and how to fix it.
    fn codex_ready(&self) -> bool {
        if Path::new(codex::CODEX_BIN).is_file() {
            return true;
        }
        self.check_codex();
        self.show_page(window::PAGE_CONVERSATIONS);
        false
    }

    pub(in crate::desktop::macos) fn import_binding(&self) {
        if self.meta().binding.is_some() || self.core().pairing.is_some() || !self.codex_ready() {
            return;
        }
        let sheet = Sheet::new(say(
            "Use your existing WeChat bot?",
            "导入现有的微信机器人？",
        ))
        .subtitle(say(
            "Uses the bot of OpenClaw on this Mac, without scanning.",
            "使用本机 OpenClaw 的机器人，无需扫码。",
        ))
        .callout(
            Tone::Warning,
            say("Only for your own WeChat account", "只用于你自己的微信账号"),
            say(
                "It can then message Codex here. Stop the old gateway first.",
                "该账号将能向本机 Codex 发消息。请先停止旧网关。",
            ),
        )
        .fact(
            say("Copied", "复制内容"),
            say("The bot token, into the Keychain", "机器人令牌，存入钥匙串"),
        )
        .fact(
            say("Not copied", "不复制"),
            say(
                "Permissions; original files stay unchanged",
                "权限；原文件保持不变",
            ),
        )
        .safe(say("Cancel", "取消"))
        .primary(say("Import Pairing", "导入绑定"), Intent::Grant);
        if self.show(sheet) != Answer::Primary {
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
            Err(e) => self.inform(
                Tone::Warning,
                say("Could not import this bot", "无法导入这个机器人"),
                tr(e),
                say(
                    "Nothing was saved. You can pair by scanning a QR code instead.",
                    "没有保存任何内容。你也可以改用扫码绑定。",
                ),
            ),
        }
        self.refresh_menu(true);
    }

    pub(in crate::desktop::macos) fn begin_pairing(&self) {
        if self.meta().binding.is_some() || self.core().pairing.is_some() || !self.codex_ready() {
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
        let (w, h) = WINDOW;
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                mtm.alloc(),
                rect(0., 0., w, h),
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::FullSizeContentView,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        unsafe { window.setReleasedWhenClosed(false) };
        window.setTitle(&ns("wx2gpt · Pair WeChat"));
        window.setTitlebarAppearsTransparent(true);
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        let app = NSApplication::sharedApplication(mtm);
        let p = style::palette_for(&app.effectiveAppearance());
        style::set_current(p);
        let root = Surface::new(mtm, rect(0., 0., w, h), Fill::Canvas, 0.);
        window.setContentView(Some(&root));
        label(
            &root,
            tr("Pair WeChat"),
            rect(28., h - 68., w - 56., 30.),
            Type::Title,
            p.text,
        );
        // The code keeps its own white margin, so it scans in dark mode too.
        let card = surface(
            &root,
            rect(50., 150., 300., 300.),
            Fill::Surface,
            style::SURFACE_RADIUS,
        );
        let image = NSImageView::new(mtm);
        image.setFrame(rect(10., 10., 280., 280.));
        placeholder(&image, "qrcode.viewfinder", &style::color(p.accent));
        card.addSubview(&image);
        let label = wrapping(
            &root,
            tr("Contacting WeChat..."),
            rect(28., 70., w - 56., 66.),
            Type::Body,
            p.text,
            3,
        );
        label.setAlignment(NSTextAlignment::Center);
        self.button(
            &root,
            "Cancel",
            sel!(cancelPairing:),
            rect(28., 20., 130., 36.),
            true,
        );
        let retry = self.styled_button(
            &root,
            Kind::Primary,
            "New QR code",
            Some("arrow.clockwise"),
            sel!(retryPairing:),
            rect(170., 20., w - 198., 36.),
            false,
        );
        *self.ivars().retry.borrow_mut() = Some(objc2::rc::Retained::into_super(retry));
        window.center();
        window.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
        *self.ivars().pair_window.borrow_mut() = Some(window);
        *self.ivars().pair_image.borrow_mut() = Some(image);
        *self.ivars().pair_label.borrow_mut() = Some(label);
        *self.ivars().shown_qr.borrow_mut() = None;
    }

    pub(in crate::desktop::macos) fn end_pairing(&self) {
        if let Some(shared) = self.core_mut().pairing.take() {
            lock(&shared).cancel = true;
        }
        if let Some(w) = self.ivars().pair_window.borrow_mut().take() {
            w.close();
        }
        *self.ivars().pair_image.borrow_mut() = None;
        *self.ivars().pair_label.borrow_mut() = None;
        *self.ivars().retry.borrow_mut() = None;
        *self.ivars().shown_qr.borrow_mut() = None;
        self.refresh_menu(true);
    }

    fn set_pair_label(&self, text: &str) {
        if let Some(l) = self.ivars().pair_label.borrow().as_ref() {
            l.setStringValue(&ns(text));
        }
    }

    fn show_qr(&self, content: &str) -> bool {
        if self.ivars().shown_qr.borrow().as_deref() == Some(content) {
            return true;
        }
        let Some(bmp) = qr_image::qr_bmp(content, 8) else {
            self.set_pair_label("Could not draw the QR code.");
            return false;
        };
        let data = NSData::with_bytes(&bmp);
        let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) else {
            self.set_pair_label("Could not draw the QR code.");
            return false;
        };
        if let Some(v) = self.ivars().pair_image.borrow().as_ref() {
            v.setSymbolConfiguration(None);
            v.setContentTintColor(None);
            v.setImageScaling(NSImageScaling::ScaleProportionallyUpOrDown);
            v.setImage(Some(&img));
        }
        *self.ivars().shown_qr.borrow_mut() = Some(content.to_owned());
        true
    }

    pub(in crate::desktop::macos) fn poll_pairing(&self) {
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
                let symbol = if matches!(phase, PairingPhase::Expired) {
                    "clock.arrow.circlepath"
                } else {
                    "exclamationmark.triangle"
                };
                placeholder(view, symbol, &NSColor::systemOrangeColor());
            }
            *self.ivars().shown_qr.borrow_mut() = None;
        }
        if let Some(retry) = self.ivars().retry.borrow().as_ref() {
            retry.setEnabled(matches!(
                phase,
                PairingPhase::Failed(_)
                    | PairingPhase::Expired
                    | PairingPhase::NetworkDelay
                    | PairingPhase::Showing(_)
            ));
            // A failure retries the connection; otherwise a new code helps.
            let title = if matches!(phase, PairingPhase::Failed(_) | PairingPhase::NetworkDelay) {
                say("Retry Connection", "重试连接")
            } else {
                say("New QR code", "刷新二维码")
            };
            if retry.title().to_string() != title {
                retry.setTitle(&ns(title));
            }
        }
        match phase {
            PairingPhase::NetworkDelay => {
                self.set_pair_label("WeChat is unreachable. Retrying; check the network.")
            }
            PairingPhase::Starting => self.set_pair_label("Contacting WeChat..."),
            PairingPhase::Showing(content) => {
                if !self.show_qr(&content) {
                    return;
                }
                self.set_pair_label(
                    "Scan with WeChat, then confirm on the phone. Expires in 5 minutes.",
                );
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
                self.set_pair_label("Scanned. Confirm on your phone...");
                self.confirm_and_save(c);
            }
            PairingPhase::Failed(msg) => self.set_pair_label(msg),
            PairingPhase::Expired => {
                self.set_pair_label("This code expired. Select New QR code and scan again.")
            }
            PairingPhase::Done => {}
        }
    }

    fn ask_verify_code(&self) -> Option<String> {
        let sheet = Sheet::new(say("Enter the verification code", "输入验证码"))
            .subtitle(say(
                "Enter the code shown in WeChat on your phone.",
                "输入手机微信显示的验证码。",
            ))
            .field(Field::secure(say("Verification code", "验证码")))
            .note(say("The code is not saved.", "验证码不会保存。"))
            .safe(say("Cancel Pairing", "取消绑定"))
            .primary(say("Verify", "验证"), Intent::Confirm);
        self.form(sheet, |v| {
            let code = v.first().map_or("", |c| c.trim());
            if pairing::verify_code_ok(code) {
                Ok(code.to_owned())
            } else {
                Err(Invalid::at(
                    0,
                    say(
                        "Use the 4–16 letters or digits shown in WeChat.",
                        "请输入微信中显示的 4–16 位字母或数字。",
                    ),
                ))
            }
        })
        .1
    }

    fn confirm_and_save(&self, c: Confirmed) {
        let sheet = Sheet::new(say("Pair this WeChat account?", "绑定这个微信账号？"))
            .callout(
                Tone::Warning,
                say(
                    "Only pair your own WeChat account",
                    "只绑定你自己的微信账号",
                ),
                say(
                    "Whoever controls it can use what you share here.",
                    "控制该账号的人可使用你在本机共享的内容。",
                ),
            )
            .fact(
                say("At first", "初始权限"),
                say("A read-only chat, no tools", "只读聊天，不使用工具"),
            )
            .fact(
                say("Codex chats", "Codex 会话"),
                say("Private until you add them", "添加前保持私密"),
            )
            .note(say(
                "Unpair any time in Settings.",
                "可随时在设置中解除绑定。",
            ))
            .safe(say("Discard", "放弃"))
            .primary(say("Confirm Pairing", "确认绑定"), Intent::Grant);
        if self.show(sheet) != Answer::Primary {
            self.end_pairing();
            return;
        }
        let saved = self
            .core()
            .desktop
            .save_binding(&Keychain, &c, platform::now_ms());
        drop(c);
        match saved {
            Ok(()) => {
                self.ivars().page.set(0);
                self.start_worker();
                self.show_paired();
            }
            Err(e) => {
                self.end_pairing();
                self.inform(
                    Tone::Warning,
                    say("Pairing not saved", "绑定没有保存"),
                    tr(e),
                    say(
                        "Nothing was changed. Pair again to retry.",
                        "没有做任何更改。请重新绑定。",
                    ),
                );
            }
        }
    }

    /// The pairing window after a saved pairing: what works now and the
    /// next step. Closing it ends the pairing session.
    fn show_paired(&self) {
        let Some(window) = self.ivars().pair_window.borrow().clone() else {
            return;
        };
        let mtm = self.mtm();
        let (w, h) = WINDOW;
        let p = style::palette_for(&window.effectiveAppearance());
        style::set_current(p);
        let root = Surface::new(mtm, rect(0., 0., w, h), Fill::Canvas, 0.);
        label(
            &root,
            say("WeChat paired", "微信已绑定"),
            rect(28., h - 68., w - 56., 30.),
            Type::Title,
            p.text,
        );
        let image = NSImageView::new(mtm);
        image.setFrame(rect(w / 2. - 50., 290., 100., 100.));
        placeholder(&image, "checkmark.circle.fill", &style::color(p.accent));
        root.addSubview(&image);
        // One next step, with the menu word in the phone's language.
        let menu = if self.meta().phone_english {
            "/menu"
        } else {
            "「菜单」"
        };
        let next = say(
            "Once connected, send {} to ClawBot in WeChat.\nChats stay private until you share them.",
            "连接后，在微信给 ClawBot 发{}。\n默认只读，未授权的会话不会共享。",
        )
        .replacen("{}", menu, 1);
        let text = wrapping(
            &root,
            &next,
            rect(28., 120., w - 56., 140.),
            Type::Body,
            p.text,
            7,
        );
        text.setAlignment(NSTextAlignment::Center);
        self.styled_button(
            &root,
            Kind::Secondary,
            say("Done", "完成"),
            None,
            sel!(cancelPairing:),
            rect(28., 20., 130., 36.),
            true,
        );
        self.styled_button(
            &root,
            Kind::Primary,
            say("Add a Chat…", "添加会话…"),
            Some("plus"),
            sel!(addAfterPairing:),
            rect(170., 20., w - 198., 36.),
            true,
        );
        window.setContentView(Some(&root));
        *self.ivars().pair_image.borrow_mut() = None;
        *self.ivars().pair_label.borrow_mut() = None;
        *self.ivars().retry.borrow_mut() = None;
        *self.ivars().shown_qr.borrow_mut() = None;
        window.makeKeyAndOrderFront(None);
    }

    pub(in crate::desktop::macos) fn forget(&self) {
        let meta = self.meta();
        if meta.binding.is_none() {
            return;
        }
        let shared = if english_counts() {
            format!(
                "{} chats and {} projects",
                meta.active_grants().len(),
                meta.active_project_grants().len()
            )
        } else {
            format!(
                "{} 个会话和 {} 个项目",
                meta.active_grants().len(),
                meta.active_project_grants().len()
            )
        };
        let mut sheet = Sheet::new(say("Unpair WeChat?", "解除微信绑定？"))
            .callout(
                Tone::Danger,
                say("Using wx2gpt again needs a new scan", "之后需重新扫码"),
                say(
                    "The bot token and every grant are deleted. Tasks already sent may still finish.",
                    "删除机器人令牌和所有授权。已发出的任务可能仍会完成。",
                ),
            )
            .fact(say("Grants removed", "移除的授权"), shared)
            .fact(say("Also removed", "同时移除"), say(
                "Message state and the Dot subscription",
                "消息状态和 Dot 订阅",
            ));
        if self.worker_running() {
            sheet = sheet.note(say("The connection stops now.", "连接会立即停止。"));
        }
        let sheet = sheet
            .safe(say("Cancel", "取消"))
            .primary(say("Unpair", "解除绑定"), Intent::Destructive);
        if self.show(sheet) != Answer::Primary {
            return;
        }
        self.stop_worker();
        self.core_mut().inventory = None;
        let dir = self.core().desktop.dir().to_owned();
        let r = crate::dot::events::purge(&dir, &crate::desktop::DotKeychain, None)
            .and_then(|()| self.core().desktop.forget(&Keychain));
        if r.is_ok() {
            self.ivars().page.set(0);
        }
        self.report(r);
        self.core_mut().notice = None;
        self.refresh_menu(true);
    }
}

fn english_counts() -> bool {
    crate::desktop::macos::localization::english()
}
