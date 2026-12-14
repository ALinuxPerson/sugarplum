//! AppKit scheduling, activation, and the direct input compatibility path.

use crate::{SkyLight, input::EventData, runtime};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use sugarplum_models::env::{self, skylight::ActivationMode};
use sugarplum_models::{WindowId, WindowLevel};
use sugarplum_sys::appkit::{self, Application, Event, EventQuery, EventSpec, Menu, MenuObject};
use sugarplum_sys::coregraphics::{EventField, EventKind};
use sugarplum_sys::darwin::{self, Point, RunLoopModes};
use sugarplum_sys::launchservices::Asn;
use sugarplum_sys::{cf, quartzcore};

const TRACKING_MASK: u64 = (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7);

struct Tracking {
    window: isize,
    polling: bool,
    events: VecDeque<(EventKind, Event)>,
}

// Main-thread tracking state. It holds AppKit objects, so it stays thread-local
// rather than in `SkyLight`.
thread_local! {
    static STATUS_TRACKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MENU_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
    static TRACKING: RefCell<Tracking> = const { RefCell::new(Tracking {
        window: 0, polling: false, events: VecDeque::new(),
    }) };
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
        if id <= 0 || self.window_level(WindowId(id as u32)) != WindowLevel::STATUS {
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
        if self.repaint_pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        darwin::main_after(
            move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    darwin::autorelease_pool(|| self.repaint());
                    self.repaint_pending.store(false, Ordering::Release);
                })
            },
            20,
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
        if env::skylight::activation_mode() == ActivationMode::Api {
            if active {
                app.activate_ignoring_other_apps(true);
            } else {
                app.deactivate();
            }
        } else if active != previous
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

fn appkit_event(data: &EventData, id: isize) -> Option<Event> {
    let spec = EventSpec {
        kind: data.kind,
        location: data.window_location,
        flags: data.flags,
        window: id,
    };
    match data.kind {
        EventKind::KeyDown | EventKind::KeyUp | EventKind::FlagsChanged => Event::key(
            spec,
            data.unicode(),
            data.integer(EventField::Keycode) as u16,
        ),
        _ => Event::mouse(
            spec,
            data.integer(EventField::MouseNumber) as isize,
            data.integer(EventField::ClickCount) as isize,
            data.double(EventField::Pressure) as f32,
        ),
    }
}

pub fn deliver(data: &EventData, id: WindowId) -> bool {
    let Some(app) = Application::shared() else {
        return false;
    };
    let id = id.0 as isize;
    let Some(window) = app.window_with_number(id).filter(|_| app.is_running()) else {
        return false;
    };
    let Some(event) = appkit_event(data, id) else {
        return false;
    };
    if matches!(data.kind, EventKind::LeftMouseDown | EventKind::KeyDown)
        && window.is_visible()
        && !window.is_key()
    {
        window.make_key();
    }
    send_direct(&app, event, data.kind, id);
    true
}

fn send_direct(app: &Application, event: Event, kind: EventKind, id: isize) {
    if matches!(kind, EventKind::LeftMouseDown | EventKind::RightMouseDown) {
        assert!(
            appkit::hook_next_event(next_event),
            "NSApplication nextEventMatchingMask method"
        );
        if TRACKING.with(|tracking| tracking.borrow().window == 0) {
            TRACKING.with(|tracking| tracking.borrow_mut().window = id);
            app.send_event(&event);
            TRACKING.with(|tracking| {
                let mut tracking = tracking.borrow_mut();
                tracking.window = 0;
                tracking.events.clear();
            });
            return;
        }
    }
    if TRACKING.with(|tracking| {
        tracking.borrow().window == id && (1u64 << u32::from(kind)) & TRACKING_MASK != 0
    }) {
        let polling = TRACKING.with(|tracking| {
            let mut tracking = tracking.borrow_mut();
            tracking.events.push_back((kind, event));
            tracking.polling
        });
        if polling {
            cf::stop_main();
        }
        return;
    }
    app.send_event(&event);
}

fn take_tracking_event(mask: u64, dequeue: bool) -> Option<Event> {
    TRACKING.with(|tracking| {
        let mut tracking = tracking.borrow_mut();
        let index = tracking
            .events
            .iter()
            .position(|(kind, _)| (1u64 << u32::from(*kind)) & mask != 0)?;
        if dequeue {
            tracking.events.remove(index).map(|(_, event)| event)
        } else {
            Some(tracking.events[index].1.clone())
        }
    })
}

/// Answer the nested event loop of a mouse-down that is being tracked.
fn next_event(query: &EventQuery) -> Option<Option<Event>> {
    if query.mask & TRACKING_MASK == 0 || TRACKING.with(|tracking| tracking.borrow().window == 0) {
        return None;
    }
    if let Some(event) = take_tracking_event(query.mask, query.dequeue) {
        return Some(Some(event));
    }
    let timeout = query.remaining().min(5.0);
    if timeout > 0.0 {
        // An NSCell enters a nested event loop while handling mouse-down.
        // Let the run loop consume the compositor's matching drag or release.
        TRACKING.with(|tracking| tracking.borrow_mut().polling = true);
        query.run_mode(timeout);
        TRACKING.with(|tracking| tracking.borrow_mut().polling = false);
    }
    Some(take_tracking_event(query.mask, query.dequeue))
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;
    use sugarplum_models::env::skylight::EventPath;
    use sugarplum_models::{DesktopPoint, InputSnapshot, Modifiers, MouseButton, XkbKeycode};
    use sugarplum_protocol::{InputAction, InputEvent};

    fn direct_event(action: InputAction) -> EventData {
        let input = InputEvent {
            wid: WindowId(100),
            position: DesktopPoint::zero(),
            modifiers: Modifiers::empty(),
            action,
            snapshot: InputSnapshot {
                buttons: 1,
                event_number: 1,
                click_count: 1,
                ..InputSnapshot::default()
            },
        };
        let point = Point { x: 12.0, y: 34.0 };
        Input::new()
            .build(input, point, EventPath::Direct)
            .expect("input event")
    }

    #[test]
    fn direct_events_reach_appkit_with_their_fields() {
        darwin::autorelease_pool(|| {
            // XKB keycode 38 is the A key.
            let key = direct_event(InputAction::Key {
                code: XkbKeycode(38),
                down: true,
            });
            let key = appkit_event(&key, 100).expect("key event");
            assert_eq!(
                (key.type_number(), key.key_code(), key.window_number()),
                (10, 0, 100)
            );
            assert!(!key.is_repeat());
            assert_eq!(key.characters().as_deref(), Some("a"));

            let mouse = direct_event(InputAction::Button {
                button: MouseButton::Left,
                down: true,
            });
            let mouse = appkit_event(&mouse, 100).expect("mouse event");
            assert_eq!(
                (
                    mouse.type_number(),
                    mouse.click_count(),
                    mouse.event_number(),
                    mouse.pressure()
                ),
                (1, 1, 1, 1.0)
            );
            assert_eq!(mouse.location_in_window(), Point { x: 12.0, y: 34.0 });
        });
    }
}
