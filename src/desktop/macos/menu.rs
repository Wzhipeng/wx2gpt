use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use crate::desktop::worker::Health;

use super::{login_item::login_enabled, Controller, STATE_OFF, STATE_ON};

impl Controller {
    fn item(&self, title: &str, action: Option<Sel>, enabled: bool) -> Retained<NSMenuItem> {
        let mtm = self.mtm();
        let it = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(title),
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
        let sig = format!(
            "{}|{running}|{health:?}|{login}|{pairing}|{loading}|{notice:?}|{grants:?}|{}|{}",
            meta.binding.is_some(),
            meta.auto_start,
            meta.keep_awake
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
        menu.addItem(&self.item(&format!("wx2gpt: {status}"), None, false));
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
                !pairing && !unavailable,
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
                    &format!("Revoke \"{alias}\" ({kind})..."),
                    Some(sel!(revoke:)),
                    !running,
                );
                it.setTag(i as isize);
                sub.addItem(&it);
            }
            sub.addItem(&NSMenuItem::separatorItem(mtm));
            let grant_title = if loading {
                "Loading conversations..."
            } else if running {
                "Grant a Conversation... (stop first)"
            } else {
                "Grant a Conversation..."
            };
            sub.addItem(&self.item(grant_title, Some(sel!(grant:)), !running && !loading));
            projects.setSubmenu(Some(&sub));
            menu.addItem(&projects);
        }

        menu.addItem(&NSMenuItem::separatorItem(mtm));
        let auto = self.item(
            "Start Automatically at Launch",
            Some(sel!(toggleAutoStart:)),
            paired,
        );
        auto.setState(if meta.auto_start { STATE_ON } else { STATE_OFF });
        menu.addItem(&auto);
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
