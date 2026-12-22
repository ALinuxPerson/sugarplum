//! AppKit scheduling and activation.

use crate::{SkyLight, runtime};
use std::sync::atomic::Ordering;
use std::time::Duration;
use sugarplum_models::WindowId;
use sugarplum_sys::appkit::{self, Application, Event};
use sugarplum_sys::darwin::{self, Point, RunLoopModes};
use sugarplum_sys::launchservices::Asn;
use sugarplum_sys::quartzcore;

thread_local! {
    static REPAINTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn open_application() {
    runtime::on_main(
        || {
            let status = appkit::send_open_application_event();
            tracing::debug!(status, "open-application AppleEvent");
        },
        RunLoopModes::Default,
    );
}

pub(crate) fn place_status(id: WindowId, origin: Point) {
    // Main run loop only. Takes a point in bottom-left screen coordinates.
    let window = Application::shared().and_then(|app| app.window_with_number(id.0 as isize));
    tracing::info!(
        id = id.0,
        ?origin,
        found = window.is_some(),
        "placing status window"
    );
    if let Some(window) = window {
        window.set_frame_origin(origin);
    }
}

impl SkyLight {
    /// Repaint on the main queue shortly. Requests made meanwhile are merged.
    pub fn schedule_repaint(&'static self) {
        // A request made by the repaint itself is already being served.
        if REPAINTING.get() || self.repaint_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        darwin::main_after(
            move || {
                // Cleared first, so a request that arrives while painting gets
                // its own pass instead of being dropped.
                self.repaint_pending.store(false, Ordering::Release);
                tracing::dispatcher::with_default(&dispatch, || {
                    REPAINTING.set(true);
                    darwin::autorelease_pool(|| self.repaint());
                    REPAINTING.set(false);
                })
            },
            Duration::from_millis(8),
        );
    }

    fn repaint(&'static self) {
        if let Some(app) = Application::shared() {
            app.update_windows();
        }
        quartzcore::flush_transaction();
        if self.menu_tracking() {
            self.repaint_menu_windows();
        } else {
            self.repaint_windows();
        }
    }

    pub(crate) fn activate(&'static self, active: bool) {
        let Some(app) = Application::shared() else {
            return;
        };
        // AppKit consults the menu bar owner while handling activation.
        if active {
            let status = set_current_front();
            tracing::info!(?status, "reported front app to Apple launchservicesd");
        }
        let previous = app.is_active();
        tracing::info!(requested = active, before = previous, "app activation");
        if active != previous
            && let Some(event) = Event::activation(active)
        {
            app.send_event(&event);
        }
        if active && app.key_window().is_none() {
            focus_first_window(self, &app);
        }
        // A deactivated app has no key window, which logs as 0.
        let key_window = app.key_window().map_or(0, |window| window.number());
        tracing::info!(
            active = app.is_active(),
            key_window,
            "app activation complete"
        );
        self.schedule_repaint();
    }
}

fn focus_first_window(skylight: &SkyLight, app: &Application) {
    let window = app.ordered_windows().into_iter().find(|window| {
        // The windows the app named as its menu bar are not windows to focus.
        window.is_visible()
            && window.can_become_key()
            && !u32::try_from(window.number())
                .is_ok_and(|id| skylight.is_menu_bar_window(WindowId(id)))
    });
    if let Some(window) = window {
        window.make_key();
    }
}

/// Report this process as frontmost in the default LaunchServices session.
pub fn set_current_front() -> Option<i32> {
    Asn::current().ok()??.set_front().ok()
}
