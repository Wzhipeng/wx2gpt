use super::grants::{suggest_alias, Expiry, GrantOptions};
use super::*;
use crate::platform::private_fs::testdir::TempDir;
use crate::platform::{self, lock};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

impl Secrets for MemSecrets {
    fn set(&self, a: &str, s: &str) -> Result<(), &'static str> {
        lock(&self.0).insert(a.into(), s.into());
        Ok(())
    }
    fn get(&self, a: &str) -> Result<String, &'static str> {
        lock(&self.0).get(a).cloned().ok_or("missing")
    }
    fn delete(&self, a: &str) -> Result<(), &'static str> {
        lock(&self.0).remove(a);
        Ok(())
    }
}

fn confirmed(bot: &str, owner: &str) -> Confirmed {
    Confirmed {
        bot: bot.into(),
        owner: owner.into(),
        token: "tok.1".into(),
    }
}

#[test]
fn pairing_isolation_and_forget() {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    assert!(d.worker_setup(&s).is_err());
    assert!(d
        .add_grant(
            "web",
            "11111111-1111-4111-8111-111111111111",
            "/",
            false,
            &GrantOptions::default()
        )
        .is_err());

    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), 1)
        .unwrap();
    assert_eq!(
        lock(&s.0).get("a-im-bot").map(String::as_str),
        Some("tok.1")
    );
    let raw = String::from_utf8(private_fs::read_private(&t.0.join(META_NAME), 1 << 20).unwrap())
        .unwrap();
    assert!(!raw.contains("tok.1"));

    // No silent replacement.
    assert!(d
        .save_binding(&s, &confirmed("b-im-bot", "owner2"), 2)
        .is_err());

    let cwd = config::real_canon(t.0.to_str().unwrap()).unwrap();
    d.add_grant(
        "web",
        "11111111-1111-4111-8111-111111111111",
        &cwd,
        false,
        &GrantOptions::default(),
    )
    .unwrap();
    assert!(d
        .add_grant(
            "safe",
            "22222222-2222-4222-8222-222222222222",
            &cwd,
            false,
            &GrantOptions::default()
        )
        .is_err());
    assert!(d
        .add_grant(
            "web",
            "22222222-2222-4222-8222-222222222222",
            &cwd,
            false,
            &GrantOptions::default()
        )
        .is_err());
    assert!(d
        .add_grant(
            "other",
            "11111111-1111-4111-8111-111111111111",
            &cwd,
            false,
            &GrantOptions::default()
        )
        .is_err());
    assert!(d
        .add_grant(
            "x",
            "22222222-2222-4222-8222-222222222222",
            "/nonexistent-wx2gpt",
            false,
            &GrantOptions::default()
        )
        .is_err());

    let setup = d.worker_setup(&s).unwrap();
    assert_eq!(setup.default_alias.as_deref(), Some(SAFE_ALIAS));
    let aliases: Vec<&str> = setup.routes.iter().map(|r| r.alias.as_str()).collect();
    assert_eq!(aliases, ["safe", "web"]);
    assert_eq!(d.load().unwrap().available_alias("Web"), "web-2");
    assert_eq!(d.load().unwrap().available_alias("Safe"), "project");
    assert!(setup.routes[0].allow_text_reply && setup.routes[0].mode == RouteMode::Managed);
    assert!(!setup.dot_enabled);

    // Forget removes the token, grants and state; a new owner starts clean.
    private_fs::write_private_atomic(&t.0, checkpoint::STATE_NAME, b"{}").unwrap();
    d.forget(&s).unwrap();
    assert!(lock(&s.0).is_empty());
    assert!(!t.0.join(checkpoint::STATE_NAME).exists());
    assert_eq!(d.load().unwrap().binding, None);
    d.save_binding(&s, &confirmed("b-im-bot", "owner2"), 3)
        .unwrap();
    let setup = d.worker_setup(&s).unwrap();
    assert_eq!(setup.routes.len(), 1);
}

#[test]
fn grants_are_owner_bound() {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), 1)
        .unwrap();
    let mut meta = d.load().unwrap();
    let cwd = config::real_canon(t.0.to_str().unwrap()).unwrap();
    meta.grants.push(Grant {
        alias: "stale".into(),
        thread_id: "33333333-3333-4333-8333-333333333333".into(),
        cwd,
        allow_text_reply: true,
        owner_tag: checkpoint::owner_tag("a-im-bot", "someone-else"),
        label: None,
        expires_ms: None,
    });
    d.save(&meta).unwrap();
    assert!(d.load().unwrap().active_grants().is_empty());
    assert_eq!(d.worker_setup(&s).unwrap().routes.len(), 1);
}

#[test]
fn alias_suggestions_are_valid() {
    for (name, want) in [
        ("My App", "my-app"),
        ("2048 game", "game"),
        ("\u{9a8c}\u{8bc1}", "project"),
        ("safe", "project"),
    ] {
        let a = suggest_alias(name);
        assert_eq!(a, want);
        assert!(config::valid_alias(&a));
    }
    assert!(config::valid_alias(&suggest_alias(
        "averyveryverylongprojectname"
    )));
}

#[test]
fn missing_token_fails_closed() {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), 1)
        .unwrap();
    lock(&s.0).clear();
    assert!(d.worker_setup(&s).is_err());
    assert!(d.set_flags(Some(true), None).is_ok());
    assert!(d.load().unwrap().auto_start);
}

#[test]
fn permissions_and_identity_changes_invalidate_the_worker() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    store
        .save_binding(&secrets, &confirmed("b-im-bot", "owner"), 10)
        .unwrap();
    let before = store.load().unwrap();
    store.set_flags(Some(true), Some(true)).unwrap();
    assert!(before.same_access(&store.load().unwrap()));
    store
        .add_grant(
            "desk",
            "11111111-1111-4111-8111-111111111111",
            "/",
            false,
            &GrantOptions::default(),
        )
        .unwrap();
    let granted = store.load().unwrap();
    assert!(!before.same_access(&granted));
    store.revoke_grant("desk").unwrap();
    assert!(!granted.same_access(&store.load().unwrap()));
    let mut other = before.clone();
    other.binding.as_mut().unwrap().owner = "other".into();
    assert!(!before.same_access(&other));
    assert!(!before.same_access(&Profile::default()));
    other.binding.as_mut().unwrap().bot = "../invalid".into();
    assert!(store.save(&other).is_err());
}

#[test]
fn timing_preferences_are_validated_and_never_change_access() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    store
        .save_binding(&secrets, &confirmed("c-im-bot", "owner"), 10)
        .unwrap();
    let before = store.load().unwrap();
    assert_eq!(before.timing, Timing::default());
    let custom = Timing {
        idle_minutes: 60,
        menu_minutes: 3,
        page_size: 5,
        notice_minutes: 20,
    };
    store.set_timing(custom).unwrap();
    let after = store.load().unwrap();
    assert_eq!(after.timing, custom);
    assert!(
        before.same_access(&after),
        "preferences never restart the worker"
    );
    assert!(store
        .set_timing(Timing {
            idle_minutes: 0,
            ..custom
        })
        .is_err());
    assert_eq!(store.load().unwrap().timing, custom);
    // Reset to defaults.
    store.set_timing(Timing::default()).unwrap();
    assert_eq!(store.load().unwrap().timing, Timing::default());
    // The worker receives sanitized values; forget keeps the preferences.
    store.set_timing(custom).unwrap();
    assert_eq!(store.worker_setup(&secrets).unwrap().timing, custom);
    store.forget(&secrets).unwrap();
    assert_eq!(store.load().unwrap().timing, custom);
}

#[test]
fn old_profiles_and_out_of_range_timing_load() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    store
        .save_binding(&secrets, &confirmed("d-im-bot", "owner"), 10)
        .unwrap();
    let raw = private_fs::read_private(&t.0.join(META_NAME), 1 << 20).unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    // A v0.6.0 file: no timing at all.
    v.as_object_mut().unwrap().remove("timing");
    private_fs::write_private_atomic(&t.0, META_NAME, &serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(store.load().unwrap().timing, Timing::default());
    // Hand-edited out-of-range values: the worker uses the default per field.
    v["timing"] = serde_json::json!({ "idle_minutes": 9999, "menu_minutes": 3, "page_size": 1, "notice_minutes": 2 });
    private_fs::write_private_atomic(&t.0, META_NAME, &serde_json::to_vec(&v).unwrap()).unwrap();
    let setup = store.worker_setup(&secrets).unwrap();
    assert_eq!(
        setup.timing,
        Timing {
            idle_minutes: 15,
            menu_minutes: 3,
            page_size: 8,
            notice_minutes: 0,
        }
    );
}

#[test]
fn notifications_are_opt_in_owner_bound_and_reset_on_pairing() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    // Unpaired: the switch cannot turn on.
    store.set_notifications(true).unwrap();
    assert!(!store.load().unwrap().notifications);
    store
        .save_binding(&secrets, &confirmed("e-im-bot", "owner"), 10)
        .unwrap();
    let before = store.load().unwrap();
    assert!(!before.notifications, "off after a new pairing");
    assert!(store.notify_policy("e-im-bot", "owner").is_none());
    store.set_notifications(true).unwrap();
    let on = store.load().unwrap();
    assert!(on.notifications);
    assert!(
        before.same_access(&on),
        "no restart: the worker rechecks it live"
    );
    assert!(store.notify_policy("e-im-bot", "owner").is_some());
    assert!(store.notify_policy("e-im-bot", "other").is_none());
    assert!(store.notify_policy("x-im-bot", "owner").is_none());
    // Old profiles without the field stay off.
    let raw = private_fs::read_private(&t.0.join(META_NAME), 1 << 20).unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    v.as_object_mut().unwrap().remove("notifications");
    private_fs::write_private_atomic(&t.0, META_NAME, &serde_json::to_vec(&v).unwrap()).unwrap();
    assert!(!store.load().unwrap().notifications);
    // Forget and re-pair: still off.
    store.set_notifications(true).unwrap();
    store.forget(&secrets).unwrap();
    assert!(!store.load().unwrap().notifications);
    assert!(store.notify_policy("e-im-bot", "owner").is_none());
    store
        .save_binding(&secrets, &confirmed("e-im-bot", "owner"), 11)
        .unwrap();
    assert!(!store.load().unwrap().notifications);
}

#[test]
fn worker_start_uses_one_snapshot_and_fails_on_changed_access() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    store
        .save_binding(&secrets, &confirmed("f-im-bot", "owner"), 10)
        .unwrap();
    let (meta, setup) = store.worker_start(&secrets).unwrap();
    let b = meta.binding.unwrap();
    assert_eq!(
        (b.bot.as_str(), b.owner.as_str()),
        (setup.account.bot.as_str(), setup.account.owner.as_str())
    );

    /// Changes access while the token is read, like a slow Keychain prompt.
    struct Racing<'a>(&'a ProfileStore, &'a MemSecrets);
    impl Secrets for Racing<'_> {
        fn set(&self, a: &str, s: &str) -> Result<(), &'static str> {
            self.1.set(a, s)
        }
        fn get(&self, a: &str) -> Result<String, &'static str> {
            let cwd = config::real_canon("/").unwrap();
            let _ = self.0.add_grant(
                "late",
                "11111111-1111-4111-8111-111111111111",
                &cwd,
                false,
                &GrantOptions::default(),
            );
            self.1.get(a)
        }
        fn delete(&self, a: &str) -> Result<(), &'static str> {
            self.1.delete(a)
        }
    }
    let racing = Racing(&store, &secrets);
    assert!(store.worker_start(&racing).is_err());
}

const WEB: &str = "11111111-1111-4111-8111-111111111111";

fn paired() -> (TempDir, ProfileStore, MemSecrets, String) {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), 1)
        .unwrap();
    let cwd = config::real_canon(t.0.to_str().unwrap()).unwrap();
    (t, d, s, cwd)
}

#[test]
fn grants_carry_a_checked_nickname_and_an_end() {
    let (_t, d, s, cwd) = paired();
    let week = GrantOptions {
        label: Some(" 支付 ".into()),
        expires_ms: Expiry::Week.until(platform::now_ms()),
    };
    d.add_grant("web", WEB, &cwd, true, &week).unwrap();
    let meta = d.load().unwrap();
    let grant = meta.active_grants()[0];
    assert_eq!(grant.label.as_deref(), Some("支付"));
    assert!(grant.expires_ms.is_some_and(|end| end > platform::now_ms()));
    assert_eq!(
        d.worker_setup(&s).unwrap().routes[1].label.as_deref(),
        Some("支付")
    );
    for bad in [
        GrantOptions {
            label: Some("/Users/x".into()),
            expires_ms: None,
        },
        GrantOptions {
            label: None,
            expires_ms: Some(1),
        },
    ] {
        assert!(d
            .add_grant(
                "other",
                "22222222-2222-4222-8222-222222222222",
                &cwd,
                false,
                &bad
            )
            .is_err());
    }
    // An expired grant is inert everywhere.
    let mut meta = d.load().unwrap();
    meta.grants[0].expires_ms = Some(1);
    d.save(&meta).unwrap();
    assert!(d.load().unwrap().active_grants().is_empty());
    assert_eq!(d.worker_setup(&s).unwrap().routes.len(), 1);
}

#[test]
fn desktop_access_rechecks_the_saved_grant_and_reply_policy() {
    use crate::gateway::{Access, GrantRef};
    let (_t, d, s, cwd) = paired();
    d.add_grant("web", WEB, &cwd, true, &GrantOptions::default())
        .unwrap();
    let access = DesktopAccess {
        store: d.clone(),
        bot: "a-im-bot".into(),
        owner: "owner1".into(),
    };
    let web = |replies| GrantRef {
        alias: "web",
        id: Some(WEB),
        replies,
    };
    assert!(access.bound());
    assert!(access.granted(web(true)));
    let before = access.revision();
    let mut meta = d.load().unwrap();
    meta.grants[0].allow_text_reply = false;
    d.save(&meta).unwrap();
    assert!(!access.granted(web(true)), "narrowed to status only");
    assert!(access.granted(web(false)));
    assert_ne!(access.revision(), before);
    assert!(!access.granted(GrantRef {
        alias: "web",
        id: Some("22222222-2222-4222-8222-222222222222"),
        replies: false,
    }));
    d.revoke_grant("web").unwrap();
    assert!(!access.granted(web(false)));
    d.forget(&s).unwrap();
    assert!(!access.bound());
}

#[test]
fn phone_preferences_are_saved_and_checked() {
    let (_t, d, s, _) = paired();
    d.set_mac_label(Some("办公室")).unwrap();
    assert!(d.set_mac_label(Some("~/secret/path")).is_err());
    d.set_dispatch_paused(true).unwrap();
    let policy = NotifyPolicy {
        hourly_cap: 3,
        quiet: Some((22 * 60, 7 * 60)),
    };
    d.set_notify_policy(policy).unwrap();
    assert!(d
        .set_notify_policy(NotifyPolicy {
            hourly_cap: 0,
            quiet: None,
        })
        .is_err());
    let setup = d.worker_setup(&s).unwrap();
    assert_eq!(setup.mac_label.as_deref(), Some("办公室"));
    assert!(setup.dispatch_paused);
    assert_eq!(
        d.notify_policy("a-im-bot", "owner1"),
        None,
        "notifications are off"
    );
    d.set_notifications(true).unwrap();
    assert_eq!(d.notify_policy("a-im-bot", "owner1"), Some(policy));
    assert_eq!(d.notify_policy("a-im-bot", "someone-else"), None);
}
