use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{sel, DefinedClass, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSMenu, NSMenuItem};
use objc2_foundation::NSString;

use crate::desktop::worker::Health;

use super::readiness::Status;
use super::status_item;
use crate::desktop::macos::window::Snapshot;
use crate::desktop::macos::{settings::login_item::login_enabled, tr, Controller};

impl Controller {
    /// Native app, Edit and Window menus, rebuilt when the language changes.
    /// Standard key equivalents go through the responder chain, so paste
    /// works in search fields and dialogs.
    pub(in crate::desktop::macos) fn install_shortcuts(&self) {
        let mtm = self.mtm();
        let main = NSMenu::new(mtm);
        let submenu = |title: &str, items: &[(&str, Option<Sel>, &str, bool)]| {
            let root = self.item(title, None, true);
            let menu = NSMenu::new(mtm);
            menu.setTitle(&NSString::from_str(tr(title)));
            for (label, action, key, ours) in items {
                if label.is_empty() {
                    menu.addItem(&NSMenuItem::separatorItem(mtm));
                    continue;
                }
                let it = if *ours {
                    self.item(label, *action, true)
                } else {
                    // Responder-chain actions (no fixed target).
                    unsafe {
                        NSMenuItem::initWithTitle_action_keyEquivalent(
                            mtm.alloc(),
                            &NSString::from_str(tr(label)),
                            *action,
                            &NSString::from_str(""),
                        )
                    }
                };
                it.setKeyEquivalent(&NSString::from_str(key));
                menu.addItem(&it);
            }
            root.setSubmenu(Some(&menu));
            main.addItem(&root);
            menu
        };
        submenu(
            "wx2gpt",
            &[
                ("Open wx2gpt", Some(sel!(showWindow:)), "", true),
                ("Settings…", Some(sel!(showSettings:)), ",", true),
                ("Before you leave", Some(sel!(preflight:)), "", true),
                ("Check for updates", Some(sel!(checkUpdates:)), "", true),
                ("", None, "", false),
                ("Hide wx2gpt", Some(sel!(hide:)), "h", false),
                ("", None, "", false),
                ("Quit wx2gpt", Some(sel!(quit:)), "q", true),
            ],
        );
        submenu(
            "Edit",
            &[
                ("Cut", Some(sel!(cut:)), "x", false),
                ("Copy", Some(sel!(copy:)), "c", false),
                ("Paste", Some(sel!(paste:)), "v", false),
                ("Select All", Some(sel!(selectAll:)), "a", false),
                ("", None, "", false),
                (
                    "Find Conversations…",
                    Some(sel!(findConversations:)),
                    "f",
                    true,
                ),
            ],
        );
        let window = submenu(
            "Window",
            &[
                ("Close", Some(sel!(performClose:)), "w", false),
                ("Minimize", Some(sel!(performMiniaturize:)), "m", false),
                ("Zoom", Some(sel!(performZoom:)), "", false),
                ("", None, "", false),
                ("Open wx2gpt", Some(sel!(showWindow:)), "", true),
            ],
        );
        let app = NSApplication::sharedApplication(mtm);
        app.setMainMenu(Some(&main));
        app.setWindowsMenu(Some(&window));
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

    pub(in crate::desktop::macos) fn refresh_menu(&self, force: bool) {
        let settings = self.core().desktop.load();
        let unavailable = settings.is_err();
        let meta = settings.unwrap_or_default();
        self.check_worker_access(&meta);
        let running = self.worker_running();
        let health = self.health();
        let login = login_enabled();
        let pairing = self.core().pairing.is_some();
        let loading = self.core().inventory.is_some() || self.core().project_catalog.is_some();
        let notice = if unavailable {
            Some("Settings unavailable. Check desktop.json and its permissions.".to_owned())
        } else {
            self.core().notice.clone()
        };
        let grants: Vec<String> = meta
            .active_grants()
            .iter()
            .map(|g| g.alias.clone())
            .collect();
        let project_grants: Vec<String> = meta
            .active_project_grants()
            .iter()
            .map(|g| g.alias.clone())
            .collect();
        let dot = self.core().worker.as_ref().map(|w| w.dot());
        let dot_setup = self.dot_signature();
        let check = self.core().check.status;
        // The active grant lists are part of the signature: a grant that
        // reaches its end changes them without changing the saved profile.
        let sig = format!(
            "{running}|{health:?}|{login}|{pairing}|{loading}|{notice:?}|{check:?}|{dot:?}|{dot_setup}|{grants:?}|{project_grants:?}|{}",
            serde_json::to_string(&meta).unwrap_or_default()
        );
        if !force && *self.ivars().menu_sig.borrow() == sig {
            return;
        }
        *self.ivars().menu_sig.borrow_mut() = sig;

        let mtm = self.mtm();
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
        self.refresh_window(Snapshot {
            meta,
            status: status.clone(),
            login,
            running,
            unavailable,
        });

        // Short status menu: state, Open, Start/Stop or Pair, Settings, Quit.
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        menu.addItem(&self.item(&format!("wx2gpt · {}", tr(&status)), None, false));
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&self.item("Open wx2gpt", Some(sel!(showWindow:)), true));
        if paired {
            let (title, action) = if running {
                ("Stop", sel!(stopWorker:))
            } else {
                ("Start", sel!(startWorker:))
            };
            menu.addItem(&self.item(title, Some(action), !unavailable));
        } else {
            menu.addItem(&self.item(
                if pairing {
                    "Pairing..."
                } else {
                    "Pair WeChat..."
                },
                Some(sel!(pair:)),
                !pairing && !unavailable && check == Status::Ready,
            ));
        }
        menu.addItem(&self.item("Before you leave", Some(sel!(preflight:)), true));
        menu.addItem(&self.item("Check for updates", Some(sel!(checkUpdates:)), true));
        let settings = self.item("Settings…", Some(sel!(showSettings:)), true);
        menu.addItem(&settings);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        menu.addItem(&self.item("Quit wx2gpt", Some(sel!(quit:)), true));

        if let Some(si) = self.ivars().status_item.borrow().as_ref() {
            si.setMenu(Some(&menu));
            status_item::describe(si, mtm, &status);
        }
    }
}
