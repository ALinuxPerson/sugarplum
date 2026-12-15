//! AppKit scheduling, activation and menus.

use crate::{SkyLight, runtime};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use sugarplum_models::{WindowId, WindowLevel};
use sugarplum_sys::appkit::{self, Application, Event, Menu, MenuObject};
use sugarplum_sys::darwin::{self, Point, RunLoopModes};
use sugarplum_sys::launchservices::Asn;
use sugarplum_sys::quartzcore;

// Menu tracking runs on the AppKit main thread.
thread_local! {
    static REPAINTING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static STATUS_TRACKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MENU_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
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

pub(crate) fn tracking_title(title: &str) -> bool {
    MENU_TITLE.with_borrow(|current| current.as_deref() == Some(title))
}

pub(crate) fn tracking_status() -> bool {
    STATUS_TRACKING.get()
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
    pub(crate) fn install_status_menu(&'static self) {
        // Install only after a sorted item registers.
        appkit::hook_status_menu(move |menu| self.status_menu(menu));
    }

    fn status_menu(&'static self, menu: Menu) -> bool {
        // AppKit invokes this on the main thread during mouseDown:. Its native
        // placement uses status-bar metrics that our display doesn't provide.
        let event = Application::shared().and_then(|app| app.current_event());
        let id = event.map_or(0, |event| event.window_number());
        if id <= 0 || self.window_level(WindowId(id as u32)) != WindowLevel::Status {
            return false;
        }
        let rect = self.cached_window_bounds(WindowId(id as u32));
        let at = Point {
            x: rect.origin.x,
            y: f64::from(self.display_config().height) - rect.origin.y - rect.size.height,
        };
        runtime::on_main(
            move || {
                let previous = STATUS_TRACKING.replace(true);
                self.popup(menu.get(), at);
                STATUS_TRACKING.set(previous);
            },
            RunLoopModes::Default,
        );
        true
    }

    /// Track a menu on the main run loop.
    fn popup(&'static self, menu: &MenuObject, at: Point) {
        let previous = MENU_TITLE.replace(Some(menu.title()));
        let choice = menu.pop_up(at);
        MENU_TITLE.set(previous);
        tracing::debug!(choice, "menu selection");
        self.schedule_repaint();
    }

    pub(crate) fn track_menu(&'static self, point: Point) {
        // Called on the main run loop.
        let Some(app) = Application::shared().filter(|app| app.is_active()) else {
            return;
        };
        let Some(bar) = app.main_menu() else {
            return;
        };
        for menu in bar.submenus() {
            let Some([top, left, bottom, right]) = menu.title_bounds() else {
                continue;
            };
            if (left..right).contains(&(point.x as i16))
                && (top..bottom).contains(&(point.y as i16))
            {
                // NSMenu takes a bottom-left screen point with a nil view.
                let at = Point {
                    x: left.into(),
                    y: f64::from(self.display_config().height) - f64::from(bottom),
                };
                self.popup(&menu, at);
                break;
            }
        }
    }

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
            8,
        );
    }

    fn repaint(&'static self) {
        if let Some(app) = Application::shared() {
            app.update_windows();
        }
        quartzcore::flush_transaction();
        self.repaint_windows();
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
            focus_first_window(&app);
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

fn focus_first_window(app: &Application) {
    let window = app.ordered_windows().into_iter().find(|window| {
        // A window without a title isn't the menu bar.
        window.is_visible()
            && window.can_become_key()
            && window.title().as_deref() != Some("Menubar")
    });
    if let Some(window) = window {
        window.make_key();
    }
}

/// Report this process as frontmost in the default LaunchServices session.
pub fn set_current_front() -> Option<i32> {
    Asn::current().ok()??.set_front().ok()
}
