//! The local notifications switch. Turning it on needs explicit consent.
//! The worker rechecks the saved switch before every notification, so
//! changing it never restarts the connection or interrupts phone work.

use super::Controller;

impl Controller {
    pub(super) fn toggle_notifications(&self) {
        let meta = self.meta();
        let enable = !meta.notifications;
        if meta.binding.is_none()
            || (enable
                && !self.alert(
                    "Allow local notifications?",
                    "Any program running as you on this Mac can then send notices to the paired WeChat. Only short, filtered texts; rate-limited, never retried; delivery depends on WeChat. You can turn this off at any time.",
                    true,
                ))
        {
            // Redraw the switch from the saved value.
            self.refresh_menu(true);
            return;
        }
        let r = self.core().desktop.set_notifications(enable);
        self.report(r);
        self.refresh_menu(true);
    }
}
