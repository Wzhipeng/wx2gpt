use super::grants::{suggest_alias, Expiry, GrantOptions};
use super::*;
use crate::gateway::Access;
use crate::platform::private_fs::testdir::TempDir;
use crate::platform::{self, lock};
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
struct MemSecrets(Mutex<HashMap<String, String>>);

/// The (synthetic) Codex account tag new grants are tied to.
const ACCOUNT: &str = "0123456789abcdef0123456789abcdef";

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
        base: crate::wechat::DEFAULT_BASE.into(),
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
            &GrantOptions::default(),
            ACCOUNT
        )
        .is_err());

    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::ReadOnly, 1)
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
        .save_binding(&s, &confirmed("b-im-bot", "owner2"), ChatMode::ReadOnly, 2)
        .is_err());

    let cwd = config::real_canon(t.0.to_str().unwrap()).unwrap();
    d.add_grant(
        "web",
        "11111111-1111-4111-8111-111111111111",
        &cwd,
        false,
        &GrantOptions::default(),
        ACCOUNT,
    )
    .unwrap();
    assert!(d
        .add_grant(
            "safe",
            "22222222-2222-4222-8222-222222222222",
            &cwd,
            false,
            &GrantOptions::default(),
            ACCOUNT
        )
        .is_err());
    assert!(d
        .add_grant(
            "web",
            "22222222-2222-4222-8222-222222222222",
            &cwd,
            false,
            &GrantOptions::default(),
            ACCOUNT
        )
        .is_err());
    assert!(d
        .add_grant(
            "other",
            "11111111-1111-4111-8111-111111111111",
            &cwd,
            false,
            &GrantOptions::default(),
            ACCOUNT
        )
        .is_err());
    assert!(d
        .add_grant(
            "x",
            "22222222-2222-4222-8222-222222222222",
            "/nonexistent-wx2gpt",
            false,
            &GrantOptions::default(),
            ACCOUNT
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
    d.save_binding(&s, &confirmed("b-im-bot", "owner2"), ChatMode::ReadOnly, 3)
        .unwrap();
    let setup = d.worker_setup(&s).unwrap();
    assert_eq!(setup.routes.len(), 1);
}

#[test]
fn grants_are_owner_bound() {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::ReadOnly, 1)
        .unwrap();
    let mut meta = d.load().unwrap();
    let cwd = config::real_canon(t.0.to_str().unwrap()).unwrap();
    meta.grants.push(Grant {
        results: false,
        alias: "stale".into(),
        thread_id: "33333333-3333-4333-8333-333333333333".into(),
        cwd,
        allow_text_reply: true,
        generation: 0,
        owner_tag: checkpoint::owner_tag("a-im-bot", "someone-else"),
        label: None,
        expires_ms: None,
        codex_account: Some(ACCOUNT.into()),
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
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::ReadOnly, 1)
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
        .save_binding(
            &secrets,
            &confirmed("b-im-bot", "owner"),
            ChatMode::ReadOnly,
            10,
        )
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
            ACCOUNT,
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
        .save_binding(
            &secrets,
            &confirmed("c-im-bot", "owner"),
            ChatMode::ReadOnly,
            10,
        )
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
        .save_binding(
            &secrets,
            &confirmed("d-im-bot", "owner"),
            ChatMode::ReadOnly,
            10,
        )
        .unwrap();
    let raw = private_fs::read_private(&t.0.join(META_NAME), 1 << 20).unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
    // A v0.6.0 file: no timing at all.
    v.as_object_mut().unwrap().remove("timing");
    private_fs::write_private_atomic(&t.0, META_NAME, &serde_json::to_vec(&v).unwrap()).unwrap();
    assert_eq!(store.load().unwrap().timing, Timing::default());
    // Hand-edited out-of-range values: the worker uses the default per field.
    v["timing"] = serde_json::json!({ "idle_minutes": 9999, "menu_minutes": 3, "page_size": 1, "notice_minutes": 1 });
    private_fs::write_private_atomic(&t.0, META_NAME, &serde_json::to_vec(&v).unwrap()).unwrap();
    let setup = store.worker_setup(&secrets).unwrap();
    assert_eq!(
        setup.timing,
        Timing {
            idle_minutes: 15,
            menu_minutes: 3,
            page_size: 8,
            notice_minutes: 2,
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
        .save_binding(
            &secrets,
            &confirmed("e-im-bot", "owner"),
            ChatMode::ReadOnly,
            10,
        )
        .unwrap();
    let before = store.load().unwrap();
    assert!(!before.notifications, "off after a new pairing");
    assert!(store
        .notify_policy(&binding_as(&store, "e-im-bot", "owner"))
        .is_none());
    store.set_notifications(true).unwrap();
    let on = store.load().unwrap();
    assert!(on.notifications);
    assert!(
        before.same_access(&on),
        "no restart: the worker rechecks it live"
    );
    assert!(store
        .notify_policy(&binding_as(&store, "e-im-bot", "owner"))
        .is_some());
    assert!(store
        .notify_policy(&binding_as(&store, "e-im-bot", "other"))
        .is_none());
    assert!(store
        .notify_policy(&binding_as(&store, "x-im-bot", "owner"))
        .is_none());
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
    assert!(store
        .notify_policy(&binding_as(&store, "e-im-bot", "owner"))
        .is_none());
    store
        .save_binding(
            &secrets,
            &confirmed("e-im-bot", "owner"),
            ChatMode::ReadOnly,
            11,
        )
        .unwrap();
    assert!(!store.load().unwrap().notifications);
}

#[test]
fn worker_start_uses_one_snapshot_and_fails_on_changed_access() {
    let t = TempDir::new();
    let store = ProfileStore::at(&t.0).unwrap();
    let secrets = MemSecrets::default();
    store
        .save_binding(
            &secrets,
            &confirmed("f-im-bot", "owner"),
            ChatMode::ReadOnly,
            10,
        )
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
                ACCOUNT,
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
const OTHER: &str = "44444444-4444-4444-8444-444444444444";
const SHOP: &str = "55555555-5555-4555-8555-555555555555";

/// The saved binding with another bot and owner (or a made-up one when
/// unpaired), as an older or foreign worker would hold it.
fn binding_as(d: &ProfileStore, bot: &str, owner: &str) -> BindingMeta {
    let saved = d.load().unwrap().binding;
    BindingMeta {
        bot: bot.into(),
        owner: owner.into(),
        ..saved.unwrap_or(BindingMeta {
            bot: String::new(),
            owner: String::new(),
            paired_ms: 1,
            base: None,
            chat: None,
            chat_since_ms: 0,
        })
    }
}

/// Access pinned to the binding saved now, as a worker starts with; another
/// owner stands for an older or different pairing.
fn access_for(d: &ProfileStore, owner: &str) -> DesktopAccess {
    let mut binding = d.load().unwrap().binding.unwrap();
    binding.owner = owner.into();
    DesktopAccess {
        store: d.clone(),
        binding,
    }
}

fn paired() -> (TempDir, ProfileStore, MemSecrets, String) {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::ReadOnly, 1)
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
    d.add_grant("web", WEB, &cwd, true, &week, ACCOUNT).unwrap();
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
                &bad,
                ACCOUNT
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
    d.add_grant("web", WEB, &cwd, true, &GrantOptions::default(), ACCOUNT)
        .unwrap();
    let access = access_for(&d, "owner1");
    let web = |replies| GrantRef {
        results: false,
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
        results: false,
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
        d.notify_policy(&binding_as(&d, "a-im-bot", "owner1")),
        None,
        "notifications are off"
    );
    d.set_notifications(true).unwrap();
    assert_eq!(
        d.notify_policy(&binding_as(&d, "a-im-bot", "owner1")),
        Some(policy)
    );
    assert_eq!(
        d.notify_policy(&binding_as(&d, "a-im-bot", "someone-else")),
        None
    );
}

#[test]
fn a_phone_pause_is_bound_to_its_pairing_and_survives_a_restart() {
    let (_t, d, s, _) = paired();
    let access = access_for(&d, "owner1");
    assert!(!access.paused());
    access.pause().unwrap();
    assert!(access.paused());
    assert!(
        d.worker_setup(&s).unwrap().dispatch_paused,
        "a new worker starts paused"
    );
    let stranger = access_for(&d, "someone-else");
    d.set_dispatch_paused(false).unwrap();
    assert!(
        stranger.pause().is_err(),
        "an older pairing never pauses this one"
    );
    assert!(!access.paused());
    assert!(stranger.paused(), "not our pairing: treated as paused");
}

#[test]
fn concurrent_changes_never_overwrite_each_other() {
    let (_t, d, _s, _) = paired();
    let threads: Vec<_> = (0..4)
        .map(|i| {
            let d = d.clone();
            std::thread::spawn(move || {
                for n in 0..25 {
                    let result = match i {
                        0 => d.set_dispatch_paused(true),
                        1 => d.set_mac_label(Some(&format!("mac{n}"))),
                        2 => d.set_phone_english(n % 2 == 0),
                        _ => d.set_flags(None, Some(n % 2 == 1)),
                    };
                    result.unwrap();
                }
            })
        })
        .collect();
    for t in threads {
        t.join().unwrap();
    }
    let meta = d.load().unwrap();
    assert!(
        meta.dispatch_paused,
        "the pause was not lost to another writer"
    );
    assert_eq!(meta.mac_label.as_deref(), Some("mac24"));
    assert!(meta.phone_english, "each writer's last value stays");
    assert!(!meta.keep_awake);
}

/// A grant saved by 0.9.0 has no Codex account. It stays visible for
/// review but cannot be used, and while it waits its status-only policy
/// still narrows anything else that covers the same chat.
#[test]
fn an_earlier_grant_waits_for_review_and_keeps_its_restrictions() {
    use crate::gateway::{Access, GrantRef};
    let (_t, d, s, cwd) = paired();
    let week = GrantOptions {
        label: Some("旧的".into()),
        expires_ms: Expiry::Week.until(platform::now_ms()),
    };
    d.add_grant("web", WEB, &cwd, false, &week, ACCOUNT)
        .unwrap();
    let mut meta = d.load().unwrap();
    meta.grants[0].codex_account = None;
    d.save(&meta).unwrap();
    let pending = d.load().unwrap().grants[0].clone();
    assert!(pending.needs_review());

    let access = access_for(&d, "owner1");
    let web = GrantRef {
        results: false,
        alias: "web",
        id: Some(WEB),
        replies: false,
    };
    assert!(
        !access.granted(web),
        "a pending record alone allows nothing"
    );
    let setup = d.worker_setup(&s).unwrap();
    assert!(setup.routes.iter().all(|r| r.alias != "web"));
    assert_eq!(setup.status_only, vec![WEB.to_owned()]);

    // Only the exact record the owner reviewed can be confirmed.
    for changed in [
        Grant {
            allow_text_reply: true,
            ..pending.clone()
        },
        Grant {
            expires_ms: None,
            ..pending.clone()
        },
        Grant {
            cwd: "/".into(),
            ..pending.clone()
        },
        Grant {
            owner_tag: checkpoint::owner_tag("a-im-bot", "someone-else"),
            ..pending.clone()
        },
    ] {
        assert!(d.confirm_grant(&changed, ACCOUNT).is_err());
    }
    assert!(d.confirm_grant(&pending, "not-an-account").is_err());
    assert!(d.load().unwrap().grants[0].needs_review());

    d.confirm_grant(&pending, ACCOUNT).unwrap();
    let confirmed = d.load().unwrap().grants[0].clone();
    assert_eq!(confirmed.codex_account.as_deref(), Some(ACCOUNT));
    assert_eq!(confirmed.label, pending.label);
    assert_eq!(confirmed.expires_ms, pending.expires_ms);
    assert!(access.granted(web));
    let route = d.worker_setup(&s).unwrap();
    let route = route.routes.iter().find(|r| r.alias == "web").unwrap();
    assert_eq!(route.codex_account.as_deref(), Some(ACCOUNT));
    assert!(!route.allow_text_reply);
    assert!(
        d.confirm_grant(&pending, ACCOUNT).is_err(),
        "a confirmed grant is not reviewed again"
    );
}

/// A view reads desktop.json once and answers like `granted` for that
/// read; another pairing's settings grant nothing.
#[test]
fn a_view_answers_from_one_read_of_the_settings() {
    use crate::gateway::{Access, GrantRef};
    let (_t, d, s, cwd) = paired();
    d.add_grant("web", WEB, &cwd, false, &GrantOptions::default(), ACCOUNT)
        .unwrap();
    let access = access_for(&d, "owner1");
    let web = |replies| GrantRef {
        results: false,
        alias: "web",
        id: Some(WEB),
        replies,
    };
    let view = access.view();
    assert!(view.granted(web(false)));
    assert!(!view.granted(web(true)), "status only");
    d.revoke_grant("web").unwrap();
    assert!(view.granted(web(false)), "the view keeps its one read");
    assert!(!access.granted(web(false)));
    assert!(!access.view().granted(web(false)));
    d.forget(&s).unwrap();
    assert!(!access.view().granted(GrantRef {
        results: false,
        alias: SAFE_ALIAS,
        id: None,
        replies: true,
    }));
}

#[test]
fn a_confirmed_server_is_kept_and_rechecked_before_use() {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    let mut c = confirmed("a-im-bot", "owner1");
    c.base = "https://idc-4.weixin.qq.com".into();
    d.save_binding(&s, &c, ChatMode::ReadOnly, 1).unwrap();
    let reopened = ProfileStore::at(&t.0).unwrap();
    assert_eq!(
        reopened.worker_setup(&s).unwrap().account.api_base(),
        "https://idc-4.weixin.qq.com",
        "kept across a restart"
    );
    // Tampered or corrupt: fails closed, never falls back to another server.
    d.update(|m| {
        m.binding.as_mut().unwrap().base = Some("https://evil.example".into());
        Ok(())
    })
    .unwrap();
    assert!(d.worker_setup(&s).is_err());
    // Profiles from before 0.9.3 have no server and use the fixed one.
    d.update(|m| {
        m.binding.as_mut().unwrap().base = None;
        Ok(())
    })
    .unwrap();
    assert_eq!(
        d.worker_setup(&s).unwrap().account.api_base(),
        crate::wechat::DEFAULT_BASE
    );
    let old: BindingMeta =
        serde_json::from_str(r#"{"bot":"a-im-bot","owner":"owner1","paired_ms":1}"#).unwrap();
    assert_eq!(old.base, None);
    // The fixed server is not written out, so older versions read the file.
    let t2 = TempDir::new();
    let d2 = ProfileStore::at(&t2.0).unwrap();
    d2.save_binding(&s, &confirmed("b-im-bot", "owner2"), ChatMode::ReadOnly, 1)
        .unwrap();
    assert_eq!(d2.load().unwrap().binding.unwrap().base, None);
}

fn default_chat(mode: ChatMode, at: u64) -> (TempDir, ProfileStore, MemSecrets) {
    let t = TempDir::new();
    let d = ProfileStore::at(&t.0).unwrap();
    let s = MemSecrets::default();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), mode, at)
        .unwrap();
    (t, d, s)
}

fn chat_ref(id: Option<&str>) -> crate::gateway::GrantRef<'_> {
    crate::gateway::GrantRef {
        results: false,
        alias: DEFAULT_ALIAS,
        id,
        replies: true,
    }
}

#[test]
fn each_level_gives_its_own_default_route_and_safe_stays_read_only() {
    for (mode, policy) in [
        (ChatMode::Mac, Some(crate::codex::ToolPolicy::Mac)),
        (
            ChatMode::FollowCodex,
            Some(crate::codex::ToolPolicy::FollowCodex),
        ),
        (
            ChatMode::Workspace,
            Some(crate::codex::ToolPolicy::Workspace),
        ),
        (ChatMode::ReadOnly, None),
    ] {
        let (_t, d, s) = default_chat(mode, 7);
        let setup = d.worker_setup(&s).unwrap();
        let safe = setup.routes.iter().find(|r| r.alias == SAFE_ALIAS).unwrap();
        assert_eq!(safe.tools, None, "safe never uses tools");
        let tools = setup.routes.iter().find(|r| r.alias == DEFAULT_ALIAS);
        assert_eq!(tools.and_then(|r| r.tools), policy, "{mode:?}");
        match policy {
            Some(_) => {
                let r = tools.unwrap();
                assert_eq!(setup.default_alias.as_deref(), Some(DEFAULT_ALIAS));
                assert_eq!(setup.default_since_ms, 7);
                assert!(r.mode == RouteMode::Managed && r.thread_id.is_none());
                assert_ne!(r.cwd, safe.cwd, "its own folder");
                assert!(r.cwd.ends_with("default-chat"));
            }
            None => {
                assert_eq!(setup.default_alias.as_deref(), Some(SAFE_ALIAS));
                assert_eq!(setup.default_since_ms, 0);
            }
        }
    }
}

#[test]
fn old_bindings_stay_read_only_until_a_choice() {
    let (_t, d, s) = default_chat(ChatMode::Mac, 1);
    d.update(|m| {
        let b = m.binding.as_mut().unwrap();
        b.chat = None;
        b.chat_since_ms = 0;
        Ok(())
    })
    .unwrap();
    let meta = d.load().unwrap();
    let b = meta.binding.as_ref().unwrap();
    assert!(b.needs_chat_choice());
    assert_eq!(b.chat_mode(), ChatMode::ReadOnly);
    let setup = d.worker_setup(&s).unwrap();
    assert!(setup.routes.iter().all(|r| r.tools.is_none()));
    let old: BindingMeta =
        serde_json::from_str(r#"{"bot":"a-im-bot","owner":"o","paired_ms":1}"#).unwrap();
    assert_eq!(old.chat_mode(), ChatMode::ReadOnly);
    assert!(
        serde_json::from_str::<BindingMeta>(
            r#"{"bot":"a-im-bot","owner":"o","paired_ms":1,"chat":"everything"}"#
        )
        .is_err(),
        "an unknown level never loads"
    );
}

#[test]
fn the_saved_level_is_rechecked_at_every_use() {
    use crate::gateway::Access;
    let (_t, d, s) = default_chat(ChatMode::Mac, 5);
    let access = access_for(&d, "owner1");
    let route = d.worker_setup(&s).unwrap();
    let tools = route
        .routes
        .iter()
        .find(|r| r.alias == DEFAULT_ALIAS)
        .unwrap();
    assert!(access.granted(tools.grant()));
    assert!(!access.granted(chat_ref(None)), "no level, no access");
    assert!(!access.granted(chat_ref(Some("workspace"))));

    // Any change stops the worker that started before it, at its next check.
    d.set_chat_mode(ChatMode::ReadOnly, 50).unwrap();
    assert!(!access.bound());
    assert!(!access.granted(tools.grant()));
    assert!(!access.granted(crate::gateway::GrantRef {
        results: false,
        alias: SAFE_ALIAS,
        id: None,
        replies: true
    }));

    // A new worker sees the new level; choosing the same level again keeps
    // the period, and an older level never comes back.
    d.set_chat_mode(ChatMode::Workspace, 60).unwrap();
    d.set_chat_mode(ChatMode::Workspace, 70).unwrap();
    let setup = d.worker_setup(&s).unwrap();
    assert_eq!(setup.default_since_ms, 60);
    let fresh = access_for(&d, "owner1");
    assert!(fresh.granted(chat_ref(Some("workspace"))));
    assert!(!fresh.granted(chat_ref(Some("mac"))));

    // Unpairing clears the choice; nothing can be set while unpaired.
    d.forget(&s).unwrap();
    assert!(d.set_chat_mode(ChatMode::Mac, 80).is_err());
    assert!(!fresh.granted(chat_ref(Some("workspace"))));
}

#[test]
fn a_tools_level_needs_a_valid_period_and_the_clock_cannot_go_back() {
    let (_t, d, s) = default_chat(ChatMode::Mac, 100);
    for since in [0, 99] {
        d.update(|m| {
            m.binding.as_mut().unwrap().chat_since_ms = since;
            Ok(())
        })
        .unwrap();
        let b = d.load().unwrap().binding.unwrap();
        assert_eq!(b.chat_mode(), ChatMode::ReadOnly, "since {since}");
        assert!(b.needs_chat_choice(), "asked again");
        assert!(d
            .worker_setup(&s)
            .unwrap()
            .routes
            .iter()
            .all(|r| r.tools.is_none()));
    }
    let missing: BindingMeta =
        serde_json::from_str(r#"{"bot":"a-im-bot","owner":"o","paired_ms":5,"chat":"mac"}"#)
            .unwrap();
    assert_eq!(
        missing.chat_mode(),
        ChatMode::ReadOnly,
        "tools without a period"
    );
    let read_only: BindingMeta =
        serde_json::from_str(r#"{"bot":"a-im-bot","owner":"o","paired_ms":5,"chat":"read_only"}"#)
            .unwrap();
    assert!(!read_only.needs_chat_choice(), "read only needs no period");

    // A clock that went back still moves the period forward.
    d.set_chat_mode(ChatMode::Workspace, 300).unwrap();
    d.set_chat_mode(ChatMode::Mac, 200).unwrap();
    assert_eq!(d.load().unwrap().binding.unwrap().chat_since_ms, 301);
    assert!(d.set_chat_mode(ChatMode::Workspace, 0).is_err(), "no clock");
    d.update(|m| {
        m.binding.as_mut().unwrap().chat_since_ms = u64::MAX;
        Ok(())
    })
    .unwrap();
    assert!(
        d.set_chat_mode(ChatMode::Workspace, 400).is_err(),
        "no overflow"
    );
    let t2 = TempDir::new();
    let d2 = ProfileStore::at(&t2.0).unwrap();
    assert!(d2
        .save_binding(&s, &confirmed("b-im-bot", "o"), ChatMode::Mac, 0)
        .is_err());
}

#[test]
fn a_re_pair_by_the_same_owner_never_passes_an_older_worker() {
    use crate::gateway::Access;
    let (_t, d, s) = default_chat(ChatMode::ReadOnly, 5);
    let old = access_for(&d, "owner1");
    assert!(old.bound());
    d.forget(&s).unwrap();
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::Mac, 9)
        .unwrap();
    assert!(!old.bound(), "same bot and owner, new pairing");
    assert!(!old.granted(chat_ref(Some("mac"))));
}

#[test]
fn notifications_and_pauses_stay_with_the_exact_pairing_a_worker_started_with() {
    use crate::notify::Gate;
    let (_t, d, s) = default_chat(ChatMode::ReadOnly, 5);
    d.set_notifications(true).unwrap();
    let started = d.load().unwrap().binding.unwrap();
    let gate = NotifyGate {
        store: d.clone(),
        binding: started.clone(),
    };
    assert!(gate.allowed());
    // Live changes to the policy and the opt-in still apply.
    let quiet = NotifyPolicy {
        hourly_cap: 2,
        quiet: Some((0, 24 * 60 - 1)),
    };
    d.set_notify_policy(quiet).unwrap();
    assert_eq!(gate.policy().map(|p| p.hourly_cap), Some(2));
    d.set_notifications(false).unwrap();
    assert!(!gate.allowed());
    d.set_notifications(true).unwrap();
    assert!(gate.allowed());

    // Each part of the binding counts: the pairing time (a re-pair with the
    // same bot and owner), the server, the default chat level and when it
    // was chosen.
    let changes: [fn(&mut BindingMeta); 4] = [
        |b| b.paired_ms += 1,
        |b| b.base = Some("https://idc-2.weixin.qq.com".into()),
        |b| b.chat = Some(ChatMode::Mac),
        |b| b.chat_since_ms += 1,
    ];
    for change in changes {
        d.update(|m| {
            change(m.binding.as_mut().unwrap());
            Ok(())
        })
        .unwrap();
        assert!(!gate.allowed(), "notifications off for the old worker");
        assert!(gate.policy().is_none());
        assert!(d.pause_for(&started).is_err(), "no pause across pairings");
        assert!(d.pause_now(&started).is_err());
        assert!(!d.load().unwrap().dispatch_paused);
        d.update(|m| {
            m.binding = Some(started.clone());
            Ok(())
        })
        .unwrap();
        assert!(gate.allowed());
    }

    // A real re-pair with the same bot and owner.
    let old = access_for(&d, "owner1");
    d.forget(&s).unwrap();
    assert!(gate.policy().is_none(), "unpaired");
    d.save_binding(&s, &confirmed("a-im-bot", "owner1"), ChatMode::ReadOnly, 9)
        .unwrap();
    d.set_notifications(true).unwrap();
    assert!(!gate.allowed());
    assert!(old.pause().is_err());
    assert!(!d.load().unwrap().dispatch_paused);
    // The new pairing's own worker pauses and notifies.
    let fresh = d.load().unwrap().binding.unwrap();
    assert!(NotifyGate {
        store: d.clone(),
        binding: fresh.clone()
    }
    .allowed());
    d.pause_for(&fresh).unwrap();
    assert!(d.load().unwrap().dispatch_paused);
}

#[test]
fn a_pause_waiting_for_the_lock_rechecks_the_pairing_after_it() {
    let (_t, d, _s) = default_chat(ChatMode::ReadOnly, 5);
    let started = d.load().unwrap().binding.unwrap();
    // Another writer holds the lock while the pairing is replaced.
    let waiter = {
        let d = d.clone();
        let started = started.clone();
        d.update(|m| {
            let handle = std::thread::spawn({
                let d = d.clone();
                move || d.pause_for(&started)
            });
            std::thread::sleep(std::time::Duration::from_millis(50));
            m.binding.as_mut().unwrap().paired_ms += 1;
            Ok(handle)
        })
        .unwrap()
    };
    assert_eq!(waiter.join().unwrap(), Err("the pairing changed"));
    assert!(!d.load().unwrap().dispatch_paused);
}

#[test]
fn returning_results_is_an_explicit_opt_in_per_grant_with_text_replies() {
    let (_t, d, s, cwd) = paired();
    let none = GrantOptions::default();
    d.add_grant("web", WEB, &cwd, true, &none, ACCOUNT).unwrap();
    d.add_grant("ops", OTHER, &cwd, false, &none, ACCOUNT)
        .unwrap();
    let route = |d: &ProfileStore, alias: &str| {
        d.worker_setup(&s)
            .unwrap()
            .routes
            .into_iter()
            .find(|r| r.alias == alias)
            .unwrap()
    };
    // Off by default, including for grants saved before 0.9.6.
    assert!(!route(&d, "web").deliver_results);
    let access = access_for(&d, "owner1");
    let web = route(&d, "web");
    assert!(access.granted(web.grant()));
    assert!(!access.granted(web.grant().for_results()));
    // Only the exact grant: the alias with another conversation is not it.
    let before = d.load().unwrap();
    let mut other = before.grants[0].clone();
    other.thread_id = OTHER.into();
    assert!(d
        .set_grant_replies(&other, ReplyLevel::AnswerAndFiles)
        .is_err());
    let started = access.revision();
    d.set_grant_replies(&before.grants[0], ReplyLevel::AnswerAndFiles)
        .unwrap();
    let after = d.load().unwrap();
    assert!(!before.same_access(&after), "a running worker restarts");
    assert_ne!(access.revision(), started, "the old worker stops sending");
    let fresh = access_for(&d, "owner1");
    let web = route(&d, "web");
    assert!(web.deliver_results);
    assert!(fresh.granted(web.grant().for_results()));
    // A saved grant narrowed to status only stops results at once.
    d.update(|m| {
        m.grants[0].allow_text_reply = false;
        Ok(())
    })
    .unwrap();
    let narrowed = access_for(&d, "owner1");
    assert!(!narrowed.granted(web.grant().for_results()));
    assert!(!route(&d, "web").deliver_results);
    // Text replies coming back later do not bring the opt-in back.
    d.update(|m| {
        m.grants[0].allow_text_reply = true;
        Ok(())
    })
    .unwrap();
    assert!(!route(&d, "web").deliver_results);
    assert!(!d.load().unwrap().grants[0].results);
    // A file carrying the opt-in on a status-only grant or one waiting for
    // review drops it on the next save, so reviewing it starts from off.
    let mut stale: Profile = serde_json::from_str(
        r#"{"version":1,"binding":null,"phone_approvals":true,"grants":[
            {"alias":"a","thread_id":"t1","cwd":"/","allow_text_reply":false,"owner_tag":"o","results":true},
            {"alias":"b","thread_id":"t2","cwd":"/","allow_text_reply":true,"owner_tag":"o","results":true}
        ]}"#,
    )
    .unwrap();
    assert!(stale.grants.iter().all(|g| !g.returns_results()));
    stale.settle_opt_ins();
    assert!(stale.grants.iter().all(|g| !g.results));
    assert!(!stale.phone_approvals, "no pairing, no approvals");
    // The default and safe chats never return results.
    let safe = route(&d, SAFE_ALIAS);
    assert!(!narrowed.granted(safe.grant().for_results()));
    // Old profiles without the field read as off.
    let raw: Profile = serde_json::from_str(
        r#"{"version":1,"binding":null,"grants":[{"alias":"x","thread_id":"t","cwd":"/","allow_text_reply":true,"owner_tag":"o"}]}"#,
    )
    .unwrap();
    assert!(!raw.grants[0].returns_results());
}

#[test]
fn project_results_and_phone_approvals_follow_their_preconditions() {
    let (_t, d, s, cwd) = paired();
    let none = GrantOptions::default();
    let project = NewProject {
        id: SHOP,
        root: &cwd,
        name: "商城",
        codex_account: ACCOUNT,
    };
    d.add_project_grant("shop", &project, false, &none).unwrap();
    let projects = |d: &ProfileStore| d.worker_setup(&s).unwrap().projects;
    let saved = |d: &ProfileStore| d.load().unwrap().project_grants[0].clone();
    // A status-only project changes in place, to answers and then files.
    d.set_project_replies(&saved(&d), ReplyLevel::Answer)
        .unwrap();
    assert!(projects(&d)[0].allow_text_reply && !projects(&d)[0].deliver_results);
    d.set_project_replies(&saved(&d), ReplyLevel::AnswerAndFiles)
        .unwrap();
    assert!(projects(&d)[0].deliver_results);
    // Back to status only ends files too; answers again don't bring them back.
    d.set_project_replies(&saved(&d), ReplyLevel::Status)
        .unwrap();
    assert!(!projects(&d)[0].allow_text_reply && !projects(&d)[0].deliver_results);
    d.set_project_replies(&saved(&d), ReplyLevel::Answer)
        .unwrap();
    assert!(!projects(&d)[0].deliver_results);

    // Phone approvals only in Follow Codex; switching away turns them off
    // in effect, and unpairing clears them.
    assert!(d.set_phone_approvals(true).is_err());
    d.set_chat_mode(ChatMode::FollowCodex, 10).unwrap();
    d.set_phone_approvals(true).unwrap();
    assert!(d.worker_setup(&s).unwrap().phone_approvals);
    d.set_chat_mode(ChatMode::Mac, 20).unwrap();
    assert!(!d.worker_setup(&s).unwrap().phone_approvals);
    // Coming back to Follow Codex needs a new opt-in.
    d.set_chat_mode(ChatMode::FollowCodex, 30).unwrap();
    assert!(!d.worker_setup(&s).unwrap().phone_approvals);
    assert!(!d.load().unwrap().phone_approvals);
    d.set_phone_approvals(true).unwrap();
    d.forget(&s).unwrap();
    assert!(!d.load().unwrap().phone_approvals);
}

#[test]
fn dot_cloud_needs_dot_and_ends_with_it() {
    let (_t, d, s, _cwd) = paired();
    let tunnel = format!("tunnel_{}", "0123456789abcdef".repeat(2));
    let helper = DotCloud {
        tunnel: Some(tunnel.clone()),
        key_saved: true,
        plugin_ready: false,
    };
    assert_eq!(d.set_dot_cloud(Some(helper.clone())), Err("Dot is off"));
    d.set_dot_events(true).unwrap();
    d.set_dot_cloud(Some(helper.clone())).unwrap();
    assert_eq!(d.load().unwrap().dot_cloud, Some(helper.clone()));
    // Never part of the worker's access: no restart for it.
    let before = d.load().unwrap();
    d.set_dot_cloud(None).unwrap();
    assert!(before.same_access(&d.load().unwrap()));
    // Malformed settings are refused, also when read back from disk.
    for bad in [
        DotCloud {
            tunnel: Some("tunnel_x".into()),
            ..DotCloud::default()
        },
        DotCloud {
            tunnel: Some(format!(" {tunnel}")),
            ..DotCloud::default()
        },
        DotCloud {
            tunnel: None,
            key_saved: true,
            plugin_ready: true,
        },
    ] {
        assert!(d.set_dot_cloud(Some(bad)).is_err());
    }
    // The user's own tunnel is a valid setup.
    let own = DotCloud {
        plugin_ready: true,
        ..DotCloud::default()
    };
    d.set_dot_cloud(Some(own)).unwrap();
    // Turning Dot off or unpairing clears it.
    d.set_dot_cloud(Some(helper.clone())).unwrap();
    d.set_dot_events(false).unwrap();
    assert_eq!(d.load().unwrap().dot_cloud, None);
    d.set_dot_events(true).unwrap();
    assert_eq!(d.load().unwrap().dot_cloud, None, "never comes back");
    d.set_dot_cloud(Some(helper)).unwrap();
    d.forget(&s).unwrap();
    assert_eq!(d.load().unwrap().dot_cloud, None);
}

#[test]
fn reply_levels_change_in_place_and_never_widen_anything_else() {
    let (_t, d, s, cwd) = paired();
    let none = GrantOptions {
        label: Some("支付".into()),
        expires_ms: Some(platform::now_ms() + 3_600_000),
    };
    d.add_grant("web", WEB, &cwd, false, &none, ACCOUNT)
        .unwrap();
    d.add_grant("ops", OTHER, &cwd, false, &none, ACCOUNT)
        .unwrap();
    let grant = |d: &ProfileStore, alias: &str| {
        d.load()
            .unwrap()
            .grants
            .into_iter()
            .find(|g| g.alias == alias)
            .unwrap()
    };
    // Status only → answers: only that grant, every other term kept.
    let was = grant(&d, "web");
    d.set_grant_replies(&was, ReplyLevel::Answer).unwrap();
    let web = grant(&d, "web");
    assert!(web.allow_text_reply && !web.results);
    assert_eq!(
        Grant {
            allow_text_reply: false,
            ..web.clone()
        },
        was,
        "nothing else changed"
    );
    assert!(
        !grant(&d, "ops").allow_text_reply,
        "others stay as they were"
    );
    // Files, then back to status only: files go too and don't come back.
    d.set_grant_replies(&web, ReplyLevel::AnswerAndFiles)
        .unwrap();
    assert!(grant(&d, "web").returns_results());
    d.set_grant_replies(&grant(&d, "web"), ReplyLevel::Status)
        .unwrap();
    let web = grant(&d, "web");
    assert!(!web.allow_text_reply && !web.results);
    d.set_grant_replies(&web, ReplyLevel::Answer).unwrap();
    assert!(!grant(&d, "web").results);
    let route = d
        .worker_setup(&s)
        .unwrap()
        .routes
        .into_iter()
        .find(|r| r.alias == "web")
        .unwrap();
    assert!(!route.deliver_results);
    // A grant waiting for a review keeps its terms.
    d.update(|m| {
        m.grants
            .iter_mut()
            .find(|g| g.alias == "ops")
            .unwrap()
            .codex_account = None;
        Ok(())
    })
    .unwrap();
    assert!(d
        .set_grant_replies(&grant(&d, "ops"), ReplyLevel::Answer)
        .is_err());
    assert!(!grant(&d, "ops").allow_text_reply);
}

#[test]
fn a_stale_review_of_the_same_alias_changes_nothing() {
    let (_t, d, _s, cwd) = paired();
    let none = GrantOptions::default();
    d.add_grant("web", WEB, &cwd, false, &none, ACCOUNT)
        .unwrap();
    let reviewed = d.load().unwrap().grants[0].clone();
    // Changed meanwhile: another level was saved under the same key.
    d.set_grant_replies(&reviewed, ReplyLevel::Answer).unwrap();
    assert_eq!(
        d.set_grant_replies(&reviewed, ReplyLevel::AnswerAndFiles),
        Err("access changed")
    );
    // Revoked and granted again with the same alias and chat but another
    // Codex account: the old review doesn't reach the new grant.
    d.update(|m| {
        m.grants.clear();
        Ok(())
    })
    .unwrap();
    let other_account = format!("{}0", &ACCOUNT[..ACCOUNT.len() - 1]);
    d.add_grant("web", WEB, &cwd, false, &none, &other_account)
        .unwrap();
    let fresh = d.load().unwrap().grants[0].clone();
    assert_eq!(
        d.set_grant_replies(&reviewed, ReplyLevel::Answer),
        Err("access changed")
    );
    assert_eq!(d.load().unwrap().grants[0], fresh);
    // Projects the same way.
    let project = NewProject {
        id: SHOP,
        root: &cwd,
        name: "商城",
        codex_account: ACCOUNT,
    };
    d.add_project_grant("shop", &project, false, &none).unwrap();
    let reviewed = d.load().unwrap().project_grants[0].clone();
    d.set_project_replies(&reviewed, ReplyLevel::Answer)
        .unwrap();
    assert_eq!(
        d.set_project_replies(&reviewed, ReplyLevel::AnswerAndFiles),
        Err("access changed")
    );
    assert!(!d.load().unwrap().project_grants[0].results);
}
