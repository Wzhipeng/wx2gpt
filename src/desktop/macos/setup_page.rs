//! Fixed destinations only. Form values are never passed to the browser.

use objc2_app_kit::NSWorkspace;
use objc2_foundation::NSURL;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SetupPage {
    Tunnels,
    ApiKeys,
    Plugins,
}

impl SetupPage {
    pub(super) fn url(self) -> &'static str {
        match self {
            Self::Tunnels => "https://platform.openai.com/settings/organization/tunnels",
            Self::ApiKeys => "https://platform.openai.com/settings/organization/api-keys",
            Self::Plugins => "https://chatgpt.com/plugins",
        }
    }

    pub(super) fn open(self) -> bool {
        NSURL::URLWithString(&super::ns(self.url()))
            .is_some_and(|u| NSWorkspace::sharedWorkspace().openURL(&u))
    }
}
