//! Register or remove the app as a login item via SMAppService.
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};

#[link(name = "ServiceManagement", kind = "framework")]
extern "C" {}

fn login_service() -> Option<Retained<AnyObject>> {
    let cls = AnyClass::get(c"SMAppService")?;
    unsafe { msg_send![cls, mainAppService] }
}

pub(in crate::desktop::macos) fn login_enabled() -> bool {
    login_service().is_some_and(|svc| {
        let status: isize = unsafe { msg_send![&*svc, status] };
        status == 1
    })
}

pub(in crate::desktop::macos) fn set_login(enabled: bool) -> bool {
    let Some(svc) = login_service() else {
        return false;
    };
    let err: *mut *mut AnyObject = std::ptr::null_mut();
    unsafe {
        if enabled {
            msg_send![&*svc, registerAndReturnError: err]
        } else {
            msg_send![&*svc, unregisterAndReturnError: err]
        }
    }
}
