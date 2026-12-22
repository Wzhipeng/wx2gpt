//! Native macOS app (AppKit through objc2): a regular Dock app with one
//! resizable window and a compact menu bar status item.
//!
//! Closing the window only hides it; Quit stops the app and its worker.
//! The main thread only drives UI. Network, Codex and pairing work run on
//! background threads and are picked up by a 0.5 s timer. The gateway runs
//! in a separate worker process that stops when this app quits or crashes.

mod access;
mod app;
mod dot;
mod localization;
mod notifications;
mod pairing;
mod placement;
mod settings;
mod setup_page;
mod sheet;
mod window;

use access::{project_picker::ProjectSlot, projects::InventorySlot};
use app::readiness;
use localization::{ns, say, tr};
use pairing::window::PairingState;
use settings::login_item::{login_enabled, set_login};
use sheet::{Answer, Intent, Sheet, Tone};

use std::cell::{Cell, RefCell};
use std::fs::File;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSButton,
    NSImageView, NSScrollView, NSStatusItem, NSTextField, NSWindow, NSWindowDelegate,
};
use objc2_foundation::{
    NSNotification, NSObject, NSObjectProtocol, NSRunLoop, NSRunLoopCommonModes, NSTimer,
};

use crate::desktop::worker::{Health, Worker};
use crate::desktop::{Profile, ProfileStore};

struct AppState {
    desktop: ProfileStore,
    _app_lock: File,
    worker: Option<Worker>,
    last_restart: Option<Instant>,
    preflight: Option<std::sync::mpsc::Receiver<app::preflight::Report>>,
    updater: Option<Retained<AnyObject>>,
    version_check: Option<std::sync::mpsc::Receiver<Option<app::updates::Version>>>,
    pairing: Option<Arc<Mutex<PairingState>>>,
    inventory: Option<InventorySlot>,
    project_catalog: Option<ProjectSlot>,
    notice: Option<String>,
    check: readiness::Check,
    pending_check: Option<std::sync::mpsc::Receiver<readiness::Check>>,
    /// Dot's guided setup and its connection helper.
    dot: dot::DotFlow,
}

pub struct Ivars {
    core: RefCell<AppState>,
    status_item: RefCell<Option<Retained<NSStatusItem>>>,
    window: RefCell<Option<Retained<NSWindow>>>,
    pair_window: RefCell<Option<Retained<NSWindow>>>,
    pair_image: RefCell<Option<Retained<NSImageView>>>,
    pair_label: RefCell<Option<Retained<NSTextField>>>,
    retry: RefCell<Option<Retained<NSButton>>>,
    shown_qr: RefCell<Option<String>>,
    menu_sig: RefCell<String>,
    /// Window state kept across renders: search, scope, copy values and
    /// the grants behind the revoke buttons.
    ui: RefCell<window::Ui>,
    in_modal: Cell<bool>,
    /// The startup steps wait for the first tick: a modal sheet before the
    /// app has finished launching would keep it from ever finishing.
    launch_pending: Cell<bool>,
    page: Cell<isize>,
    copied: RefCell<Option<window::CopiedButton>>,
    /// Inputs of the last full refresh, reused for resize relayouts.
    snapshot: RefCell<Option<window::Snapshot>>,
    /// Content size of the last render.
    drawn: Cell<(f64, f64)>,
    /// The page's scroll list and its offset from the top.
    scroll: RefCell<Option<Retained<NSScrollView>>>,
    scroll_top: Cell<f64>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WX2GPTController"]
    #[ivars = Ivars]
    pub struct Controller;

    unsafe impl NSObjectProtocol for Controller {}

    unsafe impl NSApplicationDelegate for Controller {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        #[allow(non_snake_case)]
        fn applicationShouldHandleReopen_hasVisibleWindows(&self, _app: &NSApplication, _visible: bool) -> bool {
            self.show_window();
            false
        }

        /// Any quit path (menu, Dock, logout) stops the worker first.
        #[unsafe(method(applicationWillTerminate:))]
        #[allow(non_snake_case)]
        fn applicationWillTerminate(&self, _notification: &NSNotification) {
            self.save_frame();
            self.stop_for_quit();
        }
    }

    unsafe impl NSWindowDelegate for Controller {
        /// The red close button and ⌘W hide the main window; wx2gpt keeps running.
        #[unsafe(method(windowShouldClose:))]
        #[allow(non_snake_case)]
        fn windowShouldClose(&self, sender: &NSWindow) -> bool {
            let main = self.is_main_window(sender);
            if main {
                self.save_frame();
                sender.orderOut(None);
            }
            !main
        }

        #[unsafe(method(windowDidResize:))]
        #[allow(non_snake_case)]
        fn windowDidResize(&self, _notification: &NSNotification) {
            self.relayout();
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        #[allow(non_snake_case)]
        fn windowDidEndLiveResize(&self, _notification: &NSNotification) {
            self.save_frame();
            self.relayout();
            self.center_pair_window();
        }

        #[unsafe(method(windowDidMove:))]
        #[allow(non_snake_case)]
        fn windowDidMove(&self, _notification: &NSNotification) {
            self.center_pair_window();
        }
    }

    impl Controller {
        #[unsafe(method(toggleLanguage:))]
        fn toggle_language_action(&self, _sender: Option<&AnyObject>) {
            localization::toggle();
            self.install_shortcuts();
            self.refresh_menu(true);
        }

        #[unsafe(method(changePage:))]
        fn change_page(&self, sender: &NSButton) {
            self.select_page(sender.tag());
            self.refresh_menu(true);
        }

        #[unsafe(method(showSettings:))]
        fn show_settings_action(&self, _sender: Option<&AnyObject>) {
            self.show_page(window::PAGE_SETTINGS);
        }

        #[unsafe(method(toggleNotifications:))]
        fn toggle_notifications_action(&self, _sender: Option<&AnyObject>) {
            self.toggle_notifications();
        }

        #[unsafe(method(preflight:))]
        fn preflight_action(&self,_sender:Option<&AnyObject>){self.show_window();self.start_preflight();}

        #[unsafe(method(checkUpdates:))]
        fn check_updates_action(&self,_sender:Option<&AnyObject>){self.show_window();self.check_updates();}

        #[unsafe(method(toggleSchedules:))]
        fn toggle_schedules_action(&self,_sender:Option<&AnyObject>){self.toggle_schedules();}

        #[unsafe(method(checkCodex:))]
        fn check_action(&self, _sender: Option<&AnyObject>) {
            self.check_codex();
        }

        #[unsafe(method(copyCommand:))]
        fn copy_action(&self, sender: &NSButton) {
            self.copy_command(sender);
        }

        #[unsafe(method(showWindow:))]
        fn show_window_action(&self, _sender: Option<&AnyObject>) {
            self.show_window();
        }

        #[unsafe(method(importBinding:))]
        fn import_action(&self, _sender: Option<&AnyObject>) {
            self.import_binding();
        }

        #[unsafe(method(searchConversations:))]
        fn search_conversations_action(&self, _sender: Option<&AnyObject>) {
            self.search_changed();
        }

        #[unsafe(method(scopeConversations:))]
        fn scope_conversations_action(&self, _sender: Option<&AnyObject>) {
            self.scope_changed();
        }

        #[unsafe(method(findConversations:))]
        fn find_conversations_action(&self, _sender: Option<&AnyObject>) {
            self.find();
        }

        #[unsafe(method(clearSearch:))]
        fn clear_search_action(&self, _sender: Option<&AnyObject>) {
            self.clear_search();
        }

        #[unsafe(method(removeGrant:))]
        fn remove_grant_action(&self, sender: &NSButton) {
            self.revoke(sender.tag());
        }

        #[unsafe(method(openSharedChat:))]
        fn open_shared_chat_action(&self, sender: &NSButton) {
            self.open_shared_chat(sender.tag());
        }

        #[unsafe(method(editReplies:))]
        fn edit_replies_action(&self, sender: &NSButton) {
            self.edit_replies(sender.tag());
        }

        #[unsafe(method(togglePhoneApprovals:))]
        fn toggle_phone_approvals_action(&self, _sender: Option<&AnyObject>) {
            self.toggle_phone_approvals();
        }

        #[unsafe(method(reviewGrant:))]
        fn review_grant_action(&self, sender: &NSButton) {
            self.review(sender.tag());
        }

        #[unsafe(method(grantProject:))]
        fn grant_project_action(&self, _sender: Option<&AnyObject>) {
            self.begin_project_grant();
        }

        #[unsafe(method(togglePhoneLanguage:))]
        fn toggle_phone_language(&self, _sender: Option<&AnyObject>) {
            self.toggle_phone_english();
        }

        #[unsafe(method(editTiming:))]
        fn edit_timing_action(&self, _sender: Option<&AnyObject>) {
            self.edit_timing();
        }

        #[unsafe(method(toggleDotEvents:))]
        fn toggle_dot_events_action(&self, _sender: Option<&AnyObject>) {
            self.toggle_dot_events();
        }

        #[unsafe(method(showDotCode:))]
        fn show_dot_code_action(&self, _sender: Option<&AnyObject>) {
            self.show_dot_code();
        }

        #[unsafe(method(reconnectDot:))]
        fn reconnect_dot_action(&self, _sender: Option<&AnyObject>) {
            self.reconnect_dot();
        }

        #[unsafe(method(testDot:))]
        fn test_dot_action(&self, _sender: Option<&AnyObject>) {
            self.test_dot();
        }

        #[unsafe(method(enterDotCloud:))]
        fn enter_dot_cloud_action(&self, _sender: Option<&AnyObject>) {
            self.enter_dot_cloud();
        }

        #[unsafe(method(openDotPlugins:))]
        fn open_dot_plugins_action(&self, _sender: Option<&AnyObject>) {
            self.open_dot_plugins();
        }

        #[unsafe(method(useOwnTunnel:))]
        fn use_own_tunnel_action(&self, _sender: Option<&AnyObject>) {
            self.use_own_tunnel();
        }

        #[unsafe(method(confirmDotPlugin:))]
        fn confirm_dot_plugin_action(&self, _sender: Option<&AnyObject>) {
            self.confirm_dot_plugin();
        }

        #[unsafe(method(retryDotCloud:))]
        fn retry_dot_cloud_action(&self, _sender: Option<&AnyObject>) {
            self.retry_dot_cloud();
        }

        #[unsafe(method(disconnectDotCloud:))]
        fn disconnect_dot_cloud_action(&self, _sender: Option<&AnyObject>) {
            self.disconnect_dot_cloud();
        }

        #[unsafe(method(resumeForwarding:))]
        fn resume_forwarding_action(&self, _sender: Option<&AnyObject>) {
            self.resume_forwarding();
        }

        #[unsafe(method(editChatMode:))]
        fn edit_chat_mode_action(&self, _sender: Option<&AnyObject>) {
            self.edit_chat_mode();
        }

        #[unsafe(method(editMacName:))]
        fn edit_mac_name_action(&self, _sender: Option<&AnyObject>) {
            self.edit_mac_name();
        }

        #[unsafe(method(editNotifyLimits:))]
        fn edit_notify_limits_action(&self, _sender: Option<&AnyObject>) {
            self.edit_notify_limits();
        }

        #[unsafe(method(toggleDotExcerpts:))]
        fn toggle_dot_excerpts_action(&self, _sender: Option<&AnyObject>) {
            self.toggle_dot_excerpts();
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _timer: &NSTimer) {
            self.on_tick();
        }

        #[unsafe(method(startWorker:))]
        fn start_worker_action(&self, _sender: Option<&AnyObject>) {
            self.start_worker();
        }

        /// Reconnect from a failed or offline state: a fresh start with the
        /// saved settings, never a change of access.
        #[unsafe(method(reconnect:))]
        fn reconnect_action(&self, _sender: Option<&AnyObject>) {
            self.stop_worker();
            self.start_worker();
        }

        #[unsafe(method(stopWorker:))]
        fn stop_worker_action(&self, _sender: Option<&AnyObject>) {
            self.stop_worker();
        }

        #[unsafe(method(pair:))]
        fn pair_action(&self, _sender: Option<&AnyObject>) {
            self.begin_pairing();
        }

        #[unsafe(method(retryPairing:))]
        fn retry_pairing(&self, _sender: Option<&AnyObject>) {
            self.end_pairing();
            self.begin_pairing();
        }

        /// "Add a Chat…" in the pairing window after a saved pairing.
        #[unsafe(method(addAfterPairing:))]
        fn add_after_pairing(&self, _sender: Option<&AnyObject>) {
            self.end_pairing();
            self.begin_grant();
        }

        #[unsafe(method(cancelPairing:))]
        fn cancel_pairing_action(&self, _sender: Option<&AnyObject>) {
            self.end_pairing();
        }

        #[unsafe(method(forget:))]
        fn forget_action(&self, _sender: Option<&AnyObject>) {
            self.forget();
        }

        #[unsafe(method(grant:))]
        fn grant_action(&self, _sender: Option<&AnyObject>) {
            self.begin_grant();
        }

        #[unsafe(method(toggleAutoStart:))]
        fn toggle_auto_start(&self, _sender: Option<&AnyObject>) {
            let meta = self.meta();
            let r = self.core().desktop.set_flags(Some(!meta.auto_start), None);
            self.report(r);
            self.refresh_menu(true);
        }

        #[unsafe(method(toggleKeepAwake:))]
        fn toggle_keep_awake(&self, _sender: Option<&AnyObject>) {
            let meta = self.meta();
            let want = !meta.keep_awake;
            let mut r = self.core().desktop.set_flags(None, Some(want));
            let applied = r.is_err()
                || !self.worker_running()
                || self.core_mut().worker.as_mut().is_some_and(|worker| worker.set_awake(want));
            if !applied {
                // Put the saved switch back so it shows what the Mac does.
                r = self.core().desktop.set_flags(None, Some(meta.keep_awake));
            }
            self.ivars().ui.borrow_mut().settings_note = (!applied).then(|| say(
                "Keep Mac awake was not changed. Try again, or check System Settings › Battery › Options.",
                "未能更改保持唤醒，请重试，或检查「系统设置 › 电池 › 选项」。",
            ).to_owned());
            self.report(r);
            self.refresh_menu(true);
        }

        #[unsafe(method(toggleLogin:))]
        fn toggle_login(&self, _sender: Option<&AnyObject>) {
            let want = !login_enabled();
            // The switch is redrawn from what macOS reports, so a refusal
            // leaves it where it was, with the reason under the group.
            let refused = !set_login(want) || login_enabled() != want;
            self.ivars().ui.borrow_mut().settings_note = refused.then(|| say(
                "macOS did not change it. Check System Settings › General › Login Items, then retry.",
                "macOS 未更改登录项，请检查「系统设置 › 通用 › 登录项」后重试。",
            ).to_owned());
            self.refresh_menu(true);
        }

        #[unsafe(method(quit:))]
        fn quit_action(&self, _sender: Option<&AnyObject>) {
            self.stop_for_quit();
            NSApplication::sharedApplication(self.mtm()).terminate(None);
        }
    }
);

impl Controller {
    fn new(mtm: MainThreadMarker, core: AppState) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            core: RefCell::new(core),
            status_item: RefCell::new(None),
            window: RefCell::new(None),
            pair_window: RefCell::new(None),
            pair_image: RefCell::new(None),
            pair_label: RefCell::new(None),
            retry: RefCell::new(None),
            shown_qr: RefCell::new(None),
            menu_sig: RefCell::new(String::new()),
            ui: RefCell::new(window::Ui::default()),
            in_modal: Cell::new(false),
            launch_pending: Cell::new(true),
            page: Cell::new(window::PAGE_CONVERSATIONS),
            copied: RefCell::new(None),
            snapshot: RefCell::new(None),
            drawn: Cell::new((0., 0.)),
            scroll: RefCell::new(None),
            scroll_top: Cell::new(0.),
        });
        unsafe { msg_send![super(this), init] }
    }

    fn core(&self) -> std::cell::Ref<'_, AppState> {
        self.ivars().core.borrow()
    }

    fn core_mut(&self) -> std::cell::RefMut<'_, AppState> {
        self.ivars().core.borrow_mut()
    }

    fn meta(&self) -> Profile {
        self.core().desktop.load().unwrap_or_default()
    }

    fn target(&self) -> &AnyObject {
        let obj: &NSObject = self;
        obj
    }

    /// Shows why a change could not be saved; nothing else changed.
    fn report(&self, r: Result<(), &'static str>) {
        if let Err(e) = r {
            self.inform(
                Tone::Warning,
                say("Not saved", "没有保存"),
                tr(e),
                say(
                    "Nothing else changed. Retry, or check access to ~/.wx2gpt/desktop.",
                    "其他设置未变。请重试，或检查 ~/.wx2gpt/desktop 的访问权限。",
                ),
            );
        }
    }

    fn is_main_window(&self, window: &NSWindow) -> bool {
        self.ivars()
            .window
            .borrow()
            .as_ref()
            .is_some_and(|w| std::ptr::eq(&**w, window))
    }

    /// Stops the worker before the app exits. Safe to call twice.
    fn stop_for_quit(&self) {
        self.stop_dot_for_quit();
        let worker = self.core_mut().worker.take();
        if let Some(mut w) = worker {
            w.stop();
        }
    }

    fn worker_running(&self) -> bool {
        self.core_mut()
            .worker
            .as_mut()
            .is_some_and(|w| w.is_running())
    }

    fn health(&self) -> Option<Health> {
        self.core().worker.as_ref().map(|w| w.health())
    }

    fn start_worker(&self) {
        if self.worker_running() {
            return;
        }
        let meta = self.meta();
        if meta.binding.is_none() {
            return;
        }
        let started = Worker::start(&meta);
        match started {
            Ok(w) => {
                let mut core = self.core_mut();
                core.worker = Some(w);
                core.notice = None;
            }
            Err(e) => {
                let sheet = Sheet::new(say("Could not connect", "无法开始连接"))
                    .callout(
                        Tone::Warning,
                        tr(e),
                        say(
                            "wx2gpt stays stopped. Nothing was sent.",
                            "连接仍未开始，未发送任何内容。",
                        ),
                    )
                    .safe(say("Close", "关闭"))
                    .primary(say("Try Again", "重试"), Intent::Confirm);
                self.refresh_menu(true);
                if self.show(sheet) == Answer::Primary {
                    return self.start_worker();
                }
            }
        }
        self.refresh_menu(true);
    }

    fn stop_worker(&self) {
        self.end_dot_session();
        let worker = self.core_mut().worker.take();
        if let Some(mut w) = worker {
            w.stop();
            let h = w.health();
            if h != Health::Stopped {
                self.core_mut().notice = Some(h.label().to_owned());
            }
        }
        self.refresh_menu(true);
    }

    /// Stop a stale worker even if its settings were changed outside the app.
    fn check_worker_access(&self, profile: &Profile) {
        let stale = self
            .core()
            .worker
            .as_ref()
            .is_some_and(|worker| !worker.started_with.same_access(profile));
        if stale {
            self.end_dot_session();
            let worker = self.core_mut().worker.take();
            drop(worker);
            self.core_mut().notice =
                Some("Access changed. Review settings before starting.".into());
        }
    }

    /// The worker saves a pause itself before it answers the phone, so the
    /// app only redraws when one is reported. It never writes the pause
    /// from a report, which could be older than the saved settings.
    fn poll_phone_pause(&self) {
        let report = self
            .core()
            .worker
            .as_ref()
            .and_then(Worker::take_phone_report);
        if report.is_some() {
            self.refresh_menu(true);
        }
    }

    /// The worker stopped because it could not save a pause from the phone.
    /// The pause is what the owner asked for, so the app retires that
    /// worker and tries once, without stalling, to save the pause for the
    /// same pairing. A failure leaves a warning instead of retrying.
    fn keep_unsaved_pause(&self) {
        if self.health() != Some(Health::PauseUnsaved) {
            return;
        }
        let Some(mut worker) = self.core_mut().worker.take() else {
            return;
        };
        worker.stop();
        let saved = worker
            .started_with
            .binding
            .as_ref()
            .ok_or("the pairing changed")
            .and_then(|b| self.core().desktop.pause_now(b));
        self.core_mut().notice = Some(
            if saved.is_ok() {
                "Paused from WeChat. Check the settings, then resume."
            } else {
                "A pause from WeChat could not be saved. Do not start until settings can be saved."
            }
            .to_owned(),
        );
        self.refresh_menu(true);
    }

    /// Resumes forwarding: saved first; the running worker is told only
    /// after that succeeded, and it checks the saved settings again.
    fn resume_forwarding(&self) {
        let saved = self.core().desktop.set_dispatch_paused(false);
        let resumed = saved.is_ok();
        self.report(saved);
        if resumed {
            if let Some(worker) = self.core_mut().worker.as_mut() {
                worker.send_resume();
            }
        }
        self.refresh_menu(true);
    }

    /// Once, after launch. A pairing from before 0.9.3 is asked its level
    /// first; nothing connects until that is answered, and the answer (or
    /// any other change meanwhile) is read back before starting.
    fn finish_launch(&self) {
        let updater = app::updates::start();
        self.core_mut().updater = updater;
        let asks = self
            .meta()
            .binding
            .as_ref()
            .is_some_and(|b| b.needs_chat_choice());
        if asks {
            self.show_window();
            self.offer_chat_choice();
        }
        // Auto-start only for a confirmed pairing with the persistent opt-in.
        // A settings read error loads as unpaired, so it never connects.
        let meta = self.meta();
        if meta.binding.is_some() && meta.auto_start {
            self.start_worker();
        }
        if !meta.auto_start || !login_enabled() {
            self.show_window();
        }
    }

    fn on_tick(&self) {
        if self.ivars().in_modal.get() {
            return;
        }
        if self.ivars().launch_pending.replace(false) {
            self.finish_launch();
        }
        // Recover a crashed worker once per minute. Manual stop, revocation
        // and failures to read settings or credentials never enter this path.
        if self.core_mut().worker.as_mut().is_some_and(Worker::crashed) {
            let last = self.core().last_restart;
            self.stop_worker();
            if last.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                self.core_mut().last_restart = Some(Instant::now());
                self.start_worker();
            }
        }
        self.poll_phone_pause();
        self.keep_unsaved_pause();
        self.poll_check();
        self.finish_preflight();
        self.poll_updates();
        self.restore_copy_button(false);
        self.poll_pairing();
        self.poll_inventory();
        self.poll_project_catalog();
        self.sync_dot();
        self.refresh_menu(false);
        self.follow_appearance();
    }
}

/// `wx2gpt` with no arguments: the menu bar app.
pub fn run() -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or("the app must run on the main thread")?;
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let startup = ProfileStore::open().and_then(|desktop| {
        let guard = desktop.app_lock()?;
        Ok((desktop, guard))
    });
    let (desktop, app_lock) = match startup {
        Ok(pair) => pair,
        Err(reason) => {
            let alert = NSAlert::new(mtm);
            alert.setMessageText(&ns("Cannot open wx2gpt"));
            alert.setInformativeText(&ns(
                "Another wx2gpt may be running, or ~/.wx2gpt/desktop is not accessible.",
            ));
            alert.runModal();
            return Err(reason.to_owned());
        }
    };
    let controller = Controller::new(
        mtm,
        AppState {
            desktop,
            _app_lock: app_lock,
            worker: None,
            last_restart: None,
            preflight: None,
            updater: None,
            version_check: None,
            pairing: None,
            inventory: None,
            project_catalog: None,
            notice: None,
            check: readiness::Check::default(),
            pending_check: None,
            dot: dot::DotFlow::new(),
        },
    );

    app.setDelegate(Some(ProtocolObject::from_ref(&*controller)));
    controller.install_shortcuts();
    *controller.ivars().status_item.borrow_mut() = Some(app::status_item::create(mtm));
    controller.check_codex();

    let timer = unsafe {
        NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            0.5,
            controller.target(),
            sel!(tick:),
            None,
            true,
        )
    };
    unsafe { NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };

    // Startup continues in `finish_launch`, on the first tick.
    app.run();
    drop(timer);
    drop(controller);
    Ok(())
}
