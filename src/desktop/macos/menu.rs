use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use crate::desktop::worker::Health;

use super::{language, login_item::login_enabled, tr, Controller, STATE_OFF, STATE_ON};

impl Controller {
    // An accessory app has no default Edit menu. Route standard key equivalents
    // through the responder chain so users can paste a search term or alias.
    pub(super) fn install_shortcuts(&self) {
        let mtm = self.mtm();
        let main = NSMenu::new(mtm);
        let root = self.item("wx2gpt", None, true);
        let app = NSMenu::new(mtm);
        let quit = self.item("Quit wx2gpt", Some(sel!(quit:)), true);
        quit.setKeyEquivalent(&NSString::from_str("q"));
        app.addItem(&quit);
        root.setSubmenu(Some(&app));
        main.addItem(&root);
        let edit = self.item("Edit", None, true);
        let items = NSMenu::new(mtm);
        for (title, action, key) in [
            ("Cut", sel!(cut:), "x"),
            ("Copy", sel!(copy:), "c"),
            ("Paste", sel!(paste:), "v"),
            ("Select All", sel!(selectAll:), "a"),
            ("Close", sel!(performClose:), "w"),
        ] {
            unsafe {
                items.addItemWithTitle_action_keyEquivalent(
                    &super::ns(title),
                    Some(action),
                    &NSString::from_str(key),
                );
            }
        }
        edit.setSubmenu(Some(&items));
        main.addItem(&edit);
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    }

    fn item(&self, title: &str, action: Option<Sel>, enabled: bool) -> Retained<NSMenuItem> {
        let mtm = self.mtm();
        let it = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(tr(title)),
                action,
                &NSString::from_str(""),
            )
        };
        if action.is_some() {
            unsafe { it.setTarget(Some(self.target())) };
        }
        it.setEnabled(enabled);
        it
    }

    pub(super) fn refresh_menu(&self, force: bool) {
        let settings = self.core().desktop.load();
        let unavailable = settings.is_err();
        let meta = settings.unwrap_or_default();
        self.check_worker_access(&meta);
        let running = self.worker_running();
        let health = self.health();
        let login = login_enabled();
        let pairing = self.core().pairing.is_some();
        let loading = self.core().inventory.is_some();
        let notice = if unavailable {
            Some("Settings unavailable. Check desktop.json and its permissions.".to_owned())
        } else {
            self.core().notice.clone()
        };
        let grants: Vec<(String, bool)> = meta
            .active_grants()
            .iter()
            .map(|g| (g.alias.clone(), g.allow_text_reply))
            .collect();
        let project_grants: Vec<(String, bool)> = meta
            .active_project_grants()
            .iter()
            .map(|g| (g.alias.clone(), g.allow_text_reply))
            .collect();
        let loading = loading || self.core().project_catalog.is_some();
        let dot = self.core().worker.as_ref().map(|w| w.dot());
        let sig = format!(
            "{}|{running}|{health:?}|{login}|{pairing}|{loading}|{notice:?}|{grants:?}|{project_grants:?}|{}|{}|{}|{}|{dot:?}",
            meta.binding.is_some(),
            meta.auto_start,
            meta.keep_awake,
            meta.phone_english,
            meta.dot_events
        );
        *self.ivars().rendered.borrow_mut() = (
            grants.iter().map(|(a, _)| a.clone()).collect(),
            project_grants.iter().map(|(a, _)| a.clone()).collect(),
        );
        if !force && *self.ivars().menu_sig.borrow() == sig {
            return;
        }
        *self.ivars().menu_sig.borrow_mut() = sig;

        let mtm = self.mtm();
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let paired = meta.binding.is_some();
        let status = if let Some(n) = &notice {
            n.clone()
        } else if !paired {
            "Not paired".to_owned()
        } else {
            match health {
                Some(h) if running || h != Health::Starting => h.label().to_owned(),
                _ => "Stopped".to_owned(),
            }
        };
        self.refresh_window(&meta, &status, login, running, unavailable);
        menu.addItem(&self.item(&format!("wx2gpt · {}", tr(&status)), None, false));
        menu.addItem(&self.item("Open wx2gpt…", Some(sel!(showWindow:)), true));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        if paired {
            if running {
                menu.addItem(&self.item("Stop", Some(sel!(stopWorker:)), true));
            } else {
                menu.addItem(&self.item("Start", Some(sel!(startWorker:)), true));
            }
        } else {
            menu.addItem(&self.item(
                if pairing {
                    "Pairing..."
                } else {
                    "Pair WeChat..."
                },
                Some(sel!(pair:)),
                !pairing
                    && !unavailable
                    && self.core().check.status == super::readiness::Status::Ready,
            ));
        }

        if paired {
            let projects = self.item("Projects", None, true);
            let sub = NSMenu::new(mtm);
            sub.setAutoenablesItems(false);
            sub.addItem(&self.item("safe (managed, read-only, no tools)", None, false));
            for (i, (alias, text)) in grants.iter().enumerate() {
                let kind = if *text { "text replies" } else { "status only" };
                let it = self.item(
                    &format!("{} \"{alias}\" ({})…", tr("Revoke"), tr(kind)),
                    Some(sel!(revoke:)),
                    !loading,
                );
                it.setTag(i as isize);
                sub.addItem(&it);
            }
            for (i, (alias, text)) in project_grants.iter().enumerate() {
                let kind = if *text { "text replies" } else { "status only" };
                let it = self.item(
                    &format!(
                        "{} {} \"{alias}\" ({})…",
                        tr("Revoke"),
                        tr("project"),
                        tr(kind)
                    ),
                    Some(sel!(revoke:)),
                    !loading,
                );
                it.setTag(super::projects::PROJECT_TAG + i as isize);
                sub.addItem(&it);
            }
            sub.addItem(&NSMenuItem::separatorItem(mtm));
            let ready = self.core().check.status == super::readiness::Status::Ready;
            sub.addItem(&self.item(
                "Share a Project...",
                Some(sel!(grantProject:)),
                !loading && ready,
            ));
            let grant_title = if loading {
                "Loading conversations..."
            } else {
                "Grant a Conversation..."
            };
            sub.addItem(&self.item(
                grant_title,
                Some(sel!(grant:)),
                !loading && self.core().check.status == super::readiness::Status::Ready,
            ));
            projects.setSubmenu(Some(&sub));
            menu.addItem(&projects);
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&self.item(
            language::switch_title(),
            Some(sel!(toggleLanguage:)),
            !pairing,
        ));
        let auto = self.item(
            "Start Automatically at Launch",
            Some(sel!(toggleAutoStart:)),
            paired,
        );
        auto.setState(if meta.auto_start { STATE_ON } else { STATE_OFF });
        menu.addItem(&auto);
        let phone = self.item(
            "WeChat Replies in English",
            Some(sel!(togglePhoneLanguage:)),
            !pairing,
        );
        phone.setState(if meta.phone_english {
            STATE_ON
        } else {
            STATE_OFF
        });
        menu.addItem(&phone);
        menu.addItem(&self.item("Conversation Timing…", Some(sel!(editTiming:)), !pairing));
        let login_item = self.item("Open at Login", Some(sel!(toggleLogin:)), true);
        login_item.setState(if login { STATE_ON } else { STATE_OFF });
        menu.addItem(&login_item);
        let awake = self.item(
            "Keep Mac Awake on Power Adapter",
            Some(sel!(toggleKeepAwake:)),
            true,
        );
        awake.setState(if meta.keep_awake { STATE_ON } else { STATE_OFF });
        menu.addItem(&awake);
        if paired {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            menu.addItem(&self.item("Forget Pairing...", Some(sel!(forget:)), true));
        }
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&self.item("Quit wx2gpt", Some(sel!(quit:)), true));

        if let Some(si) = self.ivars().status_item.borrow().as_ref() {
            si.setMenu(Some(&menu));
        }
    }
}
