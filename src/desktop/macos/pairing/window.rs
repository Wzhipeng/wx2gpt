//! Pairing state machine, the pairing window and the owner's confirmations.
//! The window shows the code, every failure with its retry, and the result:
//! a saved pairing is reported in the same window, with the next step.

use crate::desktop::macos::placement;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{
    NSAppearanceCustomization, NSApplication, NSBackingStoreType, NSColor, NSImage, NSImageScaling,
    NSImageSymbolConfiguration, NSImageView, NSTextAlignment, NSWindow, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::NSData;

use crate::codex;
use crate::desktop::macos::settings::chat;
use crate::desktop::{ChatMode, Keychain};
use crate::platform::{self, lock};
use crate::wechat::pairing::{
    self, Confirmed, Failure, Fetch, Flow, Pairing, Progress, Reason, Step,
};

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
    /// The code is on screen; `delayed` while WeChat is briefly unreachable.
    Live {
        qr: String,
        progress: Progress,
        delayed: bool,
    },
    /// The phone asks for a code; the window asks the owner once.
    AskCode {
        again: bool,
    },
    /// The code sheet is open.
    CodeAsked,
    Confirmed(Confirmed),
    Failed(Failure),
    Done,
}

pub(in crate::desktop::macos) struct PairingState {
    phase: PairingPhase,
    /// A typed code, held only until the pairing thread takes it.
    verify_code: Option<String>,
    cancel: bool,
}

/// One short sentence per stop, with the stage code people can report.
fn failure_text(f: Failure) -> String {
    let text = match f.reason {
        Reason::Invalid => say(
            "WeChat sent a reply wx2gpt cannot use.",
            "微信返回了无法识别的结果。",
        ),
        Reason::Expired => say(
            "This code expired. Get a new QR code.",
            "二维码已过期，请刷新。",
        ),
        Reason::Blocked => say(
            "Too many codes. Try again later.",
            "验证码尝试过多，请稍后再试。",
        ),
        Reason::AlreadyBound => say(
            "This WeChat is already linked to a bot. Nothing was changed.",
            "该微信已绑定机器人，未做更改。",
        ),
        Reason::Region => say(
            "This account uses a WeChat server wx2gpt does not support.",
            "该账号使用的微信服务器暂不支持。",
        ),
        Reason::Unreachable => say(
            "Cannot reach WeChat. Check the network and retry.",
            "连不上微信，请检查网络后重试。",
        ),
        Reason::Rejected => say(
            "WeChat refused the request. Try a new QR code.",
            "微信拒绝了请求，请刷新二维码。",
        ),
    };
    format!("{text}\n{} {}", say("Code", "代码"), f.stage)
}

fn progress_text(progress: Progress) -> &'static str {
    match progress {
        Progress::Waiting => "Scan with WeChat, then confirm on the phone. Expires in 5 minutes.",
        Progress::Scanned => "Scanned. Confirm on your phone...",
        Progress::NeedCode { .. } | Progress::Verifying => say(
            "Code sent. Waiting for your phone…",
            "验证码已发送，等待手机确认…",
        ),
    }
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

/// Polls one QR until it is confirmed, fails or runs out of time. Every
/// write checks `cancel`, so a stopped attempt never touches a newer one.
fn pairing_thread(shared: Arc<Mutex<PairingState>>) {
    let set = |p: PairingPhase| {
        let mut s = lock(&shared);
        if !s.cancel {
            s.phase = p;
        }
    };
    let cancelled = || lock(&shared).cancel;
    let fail = |reason| set(PairingPhase::Failed(Failure::new(reason, "QR-START")));
    let Ok(client) = Pairing::new() else {
        return fail(Reason::Rejected);
    };
    let qr = match client.start() {
        Ok(q) => q,
        Err(Fetch::Rejected) => return fail(Reason::Rejected),
        Err(_) => return fail(Reason::Unreachable),
    };
    let created = Instant::now();
    let fresh = || created.elapsed() < pairing::QR_TTL;
    let live = |progress, delayed| PairingPhase::Live {
        qr: qr.content.clone(),
        progress,
        delayed,
    };
    let mut flow = Flow::new();
    let mut code: Option<String> = None;
    set(live(Progress::Waiting, false));
    while fresh() && !cancelled() {
        let reply = client.status(flow.host(), &qr.qrcode, code.take().as_deref());
        if !fresh() {
            break;
        }
        match flow.handle(reply) {
            Step::Poll(progress) => {
                set(live(progress, false));
                // Some servers answer at once instead of long-polling.
                thread::sleep(Duration::from_millis(600));
            }
            Step::Delay(wait) => {
                set(live(flow.progress(), true));
                thread::sleep(wait);
            }
            Step::AskCode { again } => {
                set(PairingPhase::AskCode { again });
                let Some(typed) = wait_for_code(&shared, &fresh) else {
                    break;
                };
                code = flow.send_code(&typed);
                set(live(flow.progress(), false));
            }
            Step::Done(c) => return set(PairingPhase::Confirmed(c)),
            Step::Fail(f) => return set(PairingPhase::Failed(f)),
        }
    }
    set(PairingPhase::Failed(flow.out_of_time()));
}

/// The code the owner typed, or `None` if pairing was cancelled or time ran
/// out first.
fn wait_for_code(shared: &Mutex<PairingState>, fresh: &dyn Fn() -> bool) -> Option<String> {
    loop {
        thread::sleep(Duration::from_millis(200));
        let mut s = lock(shared);
        if s.cancel || !fresh() {
            return None;
        }
        if let Some(c) = s.verify_code.take() {
            return Some(c);
        }
    }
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
        let sheet = chat::with_chat_choice(sheet, ChatMode::NEW_PAIRING);
        let (answer, mode) = self.form(sheet, |v| Ok(chat::chosen(v, 0)));
        let (Answer::Primary, Some(mode)) = (answer, mode) else {
            return;
        };
        let result = crate::wechat::load_account().and_then(|account| {
            let tag = crate::wechat::checkpoint::account_tag(&account.bot);
            let _lock = crate::platform::private_fs::BindingLock::acquire(&tag)?;
            self.core().desktop.save_binding(
                &Keychain,
                &account.into_pairing(),
                mode,
                platform::now_ms(),
            )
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

    /// Keeps the QR window centred over the main window when that moves
    /// or is resized; it is not a modal dialog, so it is left where it is
    /// when there is no visible main window.
    pub(in crate::desktop::macos) fn center_pair_window(&self) {
        let pair = self.ivars().pair_window.borrow().clone();
        let main = self.ivars().window.borrow().clone();
        if let (Some(pair), Some(main)) = (pair, main) {
            if pair.isVisible() && main.isVisible() && !main.isMiniaturized() {
                placement::center(&pair, Some(&main));
            }
        }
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
        placement::center(&window, placement::owner(mtm, Some(&window)).as_deref());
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
        if let PairingPhase::Failed(f) = phase {
            if let Some(view) = self.ivars().pair_image.borrow().as_ref() {
                let symbol = if f.reason == Reason::Expired {
                    "clock.arrow.circlepath"
                } else {
                    "exclamationmark.triangle"
                };
                placeholder(view, symbol, &NSColor::systemOrangeColor());
            }
            *self.ivars().shown_qr.borrow_mut() = None;
        }
        if let Some(retry) = self.ivars().retry.borrow().as_ref() {
            // Always available once a code exists, also when stuck after a
            // scan: it stops this attempt and shows a new code.
            retry.setEnabled(matches!(
                phase,
                PairingPhase::Failed(_) | PairingPhase::Live { .. }
            ));
            let connection = match phase {
                PairingPhase::Failed(f) => {
                    matches!(f.reason, Reason::Unreachable | Reason::Rejected)
                }
                PairingPhase::Live { delayed, .. } => delayed,
                _ => false,
            };
            let title = if connection {
                say("Retry Connection", "重试连接")
            } else {
                say("New QR code", "刷新二维码")
            };
            if retry.title().to_string() != title {
                retry.setTitle(&ns(title));
            }
        }
        match phase {
            PairingPhase::Starting => self.set_pair_label("Contacting WeChat..."),
            PairingPhase::Live {
                qr,
                progress,
                delayed,
            } => {
                if !self.show_qr(&qr) {
                    return;
                }
                let text = tr(progress_text(progress));
                if delayed {
                    let slow = say("Connection is slow; retrying…", "网络不稳，正在重试…");
                    self.set_pair_label(&format!("{text}\n{slow}"));
                } else {
                    self.set_pair_label(text);
                }
            }
            PairingPhase::AskCode { again } => {
                lock(&shared).phase = PairingPhase::CodeAsked;
                match self.ask_verify_code(again) {
                    Some(code) => lock(&shared).verify_code = Some(code),
                    None => self.end_pairing(),
                }
            }
            PairingPhase::CodeAsked | PairingPhase::Done => {}
            PairingPhase::Confirmed(c) => {
                lock(&shared).phase = PairingPhase::Done;
                self.set_pair_label(progress_text(Progress::Verifying));
                self.confirm_and_save(c);
            }
            PairingPhase::Failed(f) => self.set_pair_label(&failure_text(f)),
        }
    }

    fn ask_verify_code(&self, again: bool) -> Option<String> {
        let subtitle = if again {
            say(
                "That code did not work, or WeChat asked again. Enter the new code.",
                "验证码未通过或需重新输入，请输入新的验证码。",
            )
        } else {
            say(
                "Enter the code shown in WeChat on your phone.",
                "输入手机微信显示的验证码。",
            )
        };
        let sheet = Sheet::new(say("Enter the verification code", "输入验证码"))
            .subtitle(subtitle)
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
                    "Whoever controls it can direct Codex here, as far as the level below allows.",
                    "控制该账号的人可在下方权限内指挥本机 Codex。",
                ),
            )
            .note(say(
                "WeChat lists only the Codex chats you add. Unpair any time in Settings.",
                "微信只列出你添加的 Codex 会话。可随时在设置中解除绑定。",
            ))
            .safe(say("Discard", "放弃"))
            .primary(say("Confirm Pairing", "确认绑定"), Intent::Grant);
        let sheet = chat::with_chat_choice(sheet, ChatMode::NEW_PAIRING);
        let (answer, mode) = self.form(sheet, |v| Ok(chat::chosen(v, 0)));
        let (Answer::Primary, Some(mode)) = (answer, mode) else {
            self.end_pairing();
            return;
        };
        let saved = self
            .core()
            .desktop
            .save_binding(&Keychain, &c, mode, platform::now_ms());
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
            "Once connected, send {} to ClawBot in WeChat.\nIt lists only the Codex chats you add.",
            "连接后，在微信给 ClawBot 发{}。\n微信只列出你添加的 Codex 会话。",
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
        let bot = meta.binding.as_ref().map(|b| b.bot.clone());
        let r = crate::dot::events::purge(&dir, &crate::desktop::DotKeychain, None)
            .and_then(|()| self.forget_dot_key(bot.as_deref()))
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
