//! Only the signed distribution has a bundled updater. A source build
//! can compare the public release tag, but never installs downloaded code.
use crate::desktop::macos::{ns, say, tr, Answer, Controller, Intent, Sheet, Tone};
use objc2::{
    msg_send,
    rc::{Allocated, Retained},
    runtime::{AnyClass, AnyObject},
};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSURL};
use std::{io::Read, sync::mpsc, time::Duration};

pub(in crate::desktop::macos) type Version = [u32; 3];

fn version(tag: &str) -> Option<Version> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.');
    let mut out = [0; 3];
    for number in &mut out {
        let field = parts.next()?;
        if !field.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        *number = field.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

fn latest() -> Option<Version> {
    let r = reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .no_proxy()
        .user_agent(concat!("wx2gpt/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?
        .get("https://api.github.com/repos/Wzhipeng/wx2gpt/releases/latest")
        .send()
        .ok()?;
    if r.status() == 404 {
        return Some([0; 3]);
    }
    if !r.status().is_success() {
        return None;
    }
    let mut bytes = vec![];
    r.take(128 * 1024).read_to_end(&mut bytes).ok()?;
    let data: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    version(data["tag_name"].as_str()?)
}

pub(in crate::desktop::macos) fn start() -> Option<Retained<AnyObject>> {
    let bundle = NSBundle::mainBundle();
    bundle.objectForInfoDictionaryKey(&ns("SUPublicEDKey"))?;
    let path = bundle
        .privateFrameworksPath()?
        .stringByAppendingPathComponent(&ns("Sparkle.framework"));
    let framework = NSBundle::bundleWithPath(&path)?;
    // Only load the framework sealed inside the signed application.
    if !unsafe { framework.load() } {
        return None;
    }
    let class = AnyClass::get(c"SPUStandardUpdaterController")?;
    let nil = std::ptr::null_mut::<AnyObject>();
    unsafe {
        let allocated: Allocated<AnyObject> = msg_send![class, alloc];
        msg_send![allocated,initWithUpdaterDelegate:nil, userDriverDelegate:nil]
    }
}

impl Controller {
    pub(in crate::desktop::macos) fn check_updates(&self) {
        if let Some(u) = self.core().updater.clone() {
            unsafe {
                let _: () = msg_send![&*u,checkForUpdates:std::ptr::null_mut::<AnyObject>()];
            }
            return;
        }
        if self.core().version_check.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.core_mut().version_check = Some(rx);
        self.core_mut().notice = Some("Checking for updates…".into());
        self.refresh_menu(true);
        std::thread::spawn(move || {
            let _ = tx.send(latest());
        });
    }
    pub(in crate::desktop::macos) fn poll_updates(&self) {
        let result = self.core().version_check.as_ref().map(|rx| rx.try_recv());
        if matches!(result, None | Some(Err(mpsc::TryRecvError::Empty))) {
            return;
        }
        self.core_mut().version_check = None;
        self.core_mut().notice = None;
        self.refresh_menu(true);
        let current = env!("CARGO_PKG_VERSION");
        let msg = match result {
            Some(Ok(Some([0, 0, 0]))) => say(
                "No public release available yet.",
                "还没有公开发布的安装包。",
            )
            .to_string(),
            Some(Ok(Some(v))) if Some(v) > version(current) => format!(
                "{} {}.{}.{}",
                say("Available", "可更新到"),
                v[0],
                v[1],
                v[2]
            ),
            Some(Ok(Some(_))) => say("No newer release found.", "未发现更新版本。").to_string(),
            _ => say(
                "Update check failed. Check your network and try again.",
                "检查失败，请确认网络后重试。",
            )
            .to_string(),
        };
        let sheet = Sheet::new(tr("Check for updates"))
            .fact(say("Installed", "当前版本"), current)
            .callout(
                Tone::Info,
                msg,
                say(
                    "Local builds require manual updates.",
                    "本机构建版需要手动更新。",
                ),
            )
            .safe(say("Close", "关闭"))
            .primary(say("View releases", "查看发布页"), Intent::Confirm);
        if self.show(sheet) == Answer::Primary {
            if let Some(url) =
                NSURL::URLWithString(&ns("https://github.com/Wzhipeng/wx2gpt/releases"))
            {
                NSWorkspace::sharedWorkspace().openURL(&url);
            }
        }
    }
}
#[test]
fn accepts_stable_versions_only() {
    assert_eq!(version("v1.2.10"), Some([1, 2, 10]));
    assert!(version("1.9.0") < version("1.10.0"));
    for invalid in ["", "v1.0", "2.0.0-beta", "1.2.3.4", "../2.0.0"] {
        assert!(version(invalid).is_none())
    }
}
