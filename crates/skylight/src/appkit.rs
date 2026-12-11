//! AppKit scheduling, activation, and the direct input compatibility path.

use crate::{input::EventData, runtime, window};
use a4d_sys::{cf, darwin, objc, objc_send, xpc};
use darwin::{Point, Raw};
use objc::{Bool, Implementation, Object, Selector};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static REPAINT_PENDING: AtomicBool = AtomicBool::new(false);
static ORIGINAL_NEXT_EVENT: OnceLock<Implementation> = OnceLock::new();
const TRACKING_MASK: u64 = (1 << 2) | (1 << 4) | (1 << 6) | (1 << 7);
// NSEventTypeAppKitDefined and its NSEventSubtype values from AppKit's NSEvent.h.
const APPKIT_DEFINED_EVENT: u64 = 13;
const APPLICATION_ACTIVATED: i16 = 1;
const APPLICATION_DEACTIVATED: i16 = 2;

struct Tracking {
    window: isize,
    polling: bool,
    events: VecDeque<(u32, Object)>,
}

thread_local! {
    static LAUNCH_SERVICES: RefCell<Option<(xpc::Owned, xpc::SerialQueue)>> = const { RefCell::new(None) };
    static TRACKING: RefCell<Tracking> = const { RefCell::new(Tracking {
        window: 0, polling: false, events: VecDeque::new(),
    }) };
}

pub fn open_application() {
    runtime::on_main(
        || {
            // The SDK adapter owns the Carbon AppleEvent records and frees the reply.
            #[allow(unsafe_code)]
            let status = unsafe { darwin::a4d_open_application_event() };
            tracing::debug!(status, "open-application AppleEvent");
        },
        false,
    );
}

pub fn schedule_repaint() {
    if REPAINT_PENDING.swap(true, Ordering::AcqRel) {
        return;
    }
    let dispatch = tracing::dispatcher::get_default(Clone::clone);
    darwin::main_after(
        move || {
            tracing::dispatcher::with_default(&dispatch, || {
                darwin::autorelease_pool(repaint);
                REPAINT_PENDING.store(false, Ordering::Release);
            })
        },
        20,
    );
}

#[allow(unsafe_code)]
fn repaint() {
    unsafe {
        objc_send!(application(), c"updateWindows", () -> ());
        objc_send!(objc::class(c"CATransaction"), c"flush", () -> ());
    }
    window::repaint();
}

#[allow(unsafe_code)]
fn application() -> Raw {
    unsafe { objc_send!(objc::class(c"NSApplication"), c"sharedApplication", () -> Raw) }
}

#[allow(unsafe_code)]
fn uptime() -> f64 {
    unsafe {
        let info = objc_send!(objc::class(c"NSProcessInfo"), c"processInfo", () -> Raw);
        objc_send!(info, c"systemUptime", () -> f64)
    }
}

#[allow(unsafe_code)]
fn appkit_event(data: &EventData, id: isize) -> Raw {
    let class = objc::class(c"NSEvent");
    let kind = u64::from(data.kind);
    let point = data.window_location;
    let flags = data.flags;
    let timestamp = uptime();
    unsafe {
        if matches!(kind, 10..=12) {
            let text = data.unicode();
            let characters = objc_send!(objc::class(c"NSString"), c"stringWithCharacters:length:",
                (text.as_ptr() => *const u16, text.len() => usize) -> Raw);
            objc_send!(class, c"keyEventWithType:location:modifierFlags:timestamp:windowNumber:context:characters:charactersIgnoringModifiers:isARepeat:keyCode:",
                (kind => u64, point => Point, flags => u64, timestamp => f64, id => isize, null_mut() => Raw,
                characters => Raw, characters => Raw, Bool::NO => Bool, data.integer(9) as u16 => u16) -> Raw)
        } else {
            objc_send!(class, c"mouseEventWithType:location:modifierFlags:timestamp:windowNumber:context:eventNumber:clickCount:pressure:",
                (kind => u64, point => Point, flags => u64, timestamp => f64, id => isize, null_mut() => Raw,
                data.integer(0) as isize => isize, data.integer(1) as isize => isize, data.double(2) as f32 => f32) -> Raw)
        }
    }
}

#[allow(unsafe_code)]
pub fn deliver(data: &EventData, id: u32) -> bool {
    let app = application();
    let id = id as isize;
    unsafe {
        let window = objc_send!(app, c"windowWithWindowNumber:", (id => isize) -> Raw);
        if window.is_null() || !objc_send!(app, c"isRunning", () -> Bool).as_bool() {
            return false;
        }
        let event = appkit_event(data, id);
        if event.is_null() {
            return false;
        }
        if matches!(data.kind, 1 | 10)
            && objc_send!(window, c"isVisible", () -> Bool).as_bool()
            && !objc_send!(window, c"isKeyWindow", () -> Bool).as_bool()
        {
            objc_send!(window, c"makeKeyWindow", () -> ());
        }
        send_direct(app, event, data.kind, id);
    }
    true
}

#[allow(unsafe_code)]
unsafe fn send_direct(app: Raw, event: Raw, kind: u32, id: isize) {
    if matches!(kind, 1 | 3) {
        ORIGINAL_NEXT_EVENT.get_or_init(|| {
            // The selector signature is the AppKit x86_64 API reproduced in
            // next_event below. Installation is serialized on the main thread.
            unsafe {
                objc::replace_method(
                    c"NSApplication",
                    c"nextEventMatchingMask:untilDate:inMode:dequeue:",
                    std::mem::transmute::<*const (), Implementation>(next_event as *const ()),
                )
            }
            .expect("NSApplication nextEventMatchingMask method")
        });
        if TRACKING.with(|tracking| tracking.borrow().window == 0) {
            TRACKING.with(|tracking| tracking.borrow_mut().window = id);
            unsafe { objc_send!(app, c"sendEvent:", (event => Raw) -> ()) };
            TRACKING.with(|tracking| {
                let mut tracking = tracking.borrow_mut();
                tracking.window = 0;
                tracking.events.clear();
            });
            return;
        }
    }
    if TRACKING
        .with(|tracking| tracking.borrow().window == id && (1u64 << kind) & TRACKING_MASK != 0)
    {
        if let Some(event) = unsafe { Object::retain(event) } {
            let polling = TRACKING.with(|tracking| {
                let mut tracking = tracking.borrow_mut();
                tracking.events.push_back((kind, event));
                tracking.polling
            });
            if polling {
                cf::stop_main();
            }
        }
        return;
    }
    unsafe { objc_send!(app, c"sendEvent:", (event => Raw) -> ()) };
}

fn take_tracking_event(mask: u64, dequeue: bool) -> Raw {
    TRACKING.with(|tracking| {
        let mut tracking = tracking.borrow_mut();
        let Some(index) = tracking
            .events
            .iter()
            .position(|(kind, _)| (1u64 << kind) & mask != 0)
        else {
            return null_mut();
        };
        if dequeue {
            tracking
                .events
                .remove(index)
                .map_or(null_mut(), |(_, event)| event.autorelease())
        } else {
            tracking.events[index].1.as_raw()
        }
    })
}

#[allow(unsafe_code)]
unsafe extern "C-unwind" fn next_event(
    app: Raw,
    selector: Selector,
    mask: u64,
    until: Raw,
    mode: Raw,
    dequeue: Bool,
) -> Raw {
    if mask & TRACKING_MASK == 0 || TRACKING.with(|tracking| tracking.borrow().window == 0) {
        type NextEvent = unsafe extern "C-unwind" fn(Raw, Selector, u64, Raw, Raw, Bool) -> Raw;
        let Some(original) = ORIGINAL_NEXT_EVENT.get() else {
            return null_mut();
        };
        let original = unsafe { std::mem::transmute::<Implementation, NextEvent>(*original) };
        return unsafe { original(app, selector, mask, until, mode, dequeue) };
    }
    let event = take_tracking_event(mask, dequeue.as_bool());
    if !event.is_null() {
        return event;
    }
    let timeout = unsafe { objc_send!(until, c"timeIntervalSinceNow", () -> f64) }.min(5.0);
    if timeout > 0.0 {
        // An NSCell enters a nested event loop while handling mouse-down.
        // Let the run loop consume the compositor's matching drag or release.
        TRACKING.with(|tracking| tracking.borrow_mut().polling = true);
        unsafe { cf::run_mode(mode, timeout) };
        TRACKING.with(|tracking| tracking.borrow_mut().polling = false);
    }
    take_tracking_event(mask, dequeue.as_bool())
}

/// The event WindowServer sends an app when it gains or loses activation.
#[allow(unsafe_code)]
fn activation_event(active: bool) -> Raw {
    let subtype = if active {
        APPLICATION_ACTIVATED
    } else {
        APPLICATION_DEACTIVATED
    };
    unsafe {
        objc_send!(objc::class(c"NSEvent"),
            c"otherEventWithType:location:modifierFlags:timestamp:windowNumber:context:subtype:data1:data2:",
            (APPKIT_DEFINED_EVENT => u64, Point::default() => Point, 0 => u64, uptime() => f64,
             0 => isize, null_mut() => Raw, subtype => i16, 0 => isize, 0 => isize) -> Raw)
    }
}

#[allow(unsafe_code)]
pub fn activate(active: bool) {
    let app = application();
    if app.is_null() {
        return;
    }
    unsafe {
        let previous = objc_send!(app, c"isActive", () -> Bool).as_bool();
        tracing::info!(requested = active, before = previous, "app activation");
        if std::env::var_os("AQUA_ACTIVATION_MODE").is_some_and(|mode| mode == "api") {
            if active {
                objc_send!(app, c"activateIgnoringOtherApps:", (Bool::YES => Bool) -> ());
            } else {
                objc_send!(app, c"deactivate", () -> ());
            }
        } else if active != previous {
            objc_send!(app, c"sendEvent:", (activation_event(active) => Raw) -> ());
        }
        if active {
            if objc_send!(app, c"keyWindow", () -> Raw).is_null() {
                focus_first_window(app);
            }
            notify_launchservices();
        }
        let window = objc_send!(app, c"keyWindow", () -> Raw);
        tracing::info!(
            active = objc_send!(app, c"isActive", () -> Bool).as_bool(),
            key_window = objc_send!(window, c"windowNumber", () -> isize),
            "app activation complete"
        );
    }
    schedule_repaint();
}

#[allow(unsafe_code)]
unsafe fn focus_first_window(app: Raw) {
    unsafe {
        let windows = objc_send!(app, c"orderedWindows", () -> Raw);
        let count = objc_send!(windows, c"count", () -> usize);
        let menubar = cf::string(c"Menubar");
        let menubar = menubar.as_ref().map_or(null_mut(), cf::Object::as_raw);
        for index in 0..count {
            let window = objc_send!(windows, c"objectAtIndex:", (index => usize) -> Raw);
            if !objc_send!(window, c"isVisible", () -> Bool).as_bool()
                || !objc_send!(window, c"canBecomeKeyWindow", () -> Bool).as_bool()
            {
                continue;
            }
            let title = objc_send!(window, c"title", () -> Raw);
            if !objc_send!(title, c"isEqualToString:", (menubar => Raw) -> Bool).as_bool() {
                objc_send!(window, c"makeKeyWindow", () -> ());
                break;
            }
        }
    }
}

#[allow(unsafe_code)]
fn notify_launchservices() {
    extern "C" fn ignore_event(_: Raw, _: Raw, _: Raw) {}
    #[allow(unsafe_code)]
    extern "C" fn log_reply(_: Raw, _: Raw, reply: Raw) {
        let reply =
            unsafe { xpc::Borrowed::from_raw(reply) }.and_then(xpc::Dictionary::from_object);
        tracing::debug!(error = ?reply.map(|dict| dict.int(c"err")), "launchservicesd aqua-set-front reply");
    }
    LAUNCH_SERVICES.with(|state| {
        let mut state = state.borrow_mut();
        if state.is_none() {
            let Some(queue) = xpc::SerialQueue::create(c"aqua.lsd-front") else {
                return;
            };
            let Some(connection) =
                xpc::Connection::connect(c"com.apple.coreservices.launchservicesd", &queue)
            else {
                return;
            };
            unsafe {
                connection
                    .connection()
                    .set_handler(ignore_event, null_mut())
            };
            connection.connection().resume();
            *state = Some((connection, queue));
        }
        if let Some((connection, queue)) = state.as_ref() {
            let request = xpc::Dictionary::create();
            request
                .dictionary()
                .set_string(c"darling-op", c"aqua-set-front");
            connection
                .connection()
                .send_with_reply(request.dictionary(), queue, log_reply);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;
    use a4d_base::{AquaIpcMsg, OP_KEYBOARD_KEY, OP_POINTER_BUTTON};

    // The tests message real AppKit classes, which production code finds at
    // runtime in the host app. An empty block is enough to load the framework.
    #[allow(unsafe_code)]
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[test]
    #[allow(unsafe_code)]
    fn activation_events_are_appkit_defined() {
        darwin::autorelease_pool(|| {
            for (active, subtype) in [(true, 1), (false, 2)] {
                let event = activation_event(active);
                assert!(!event.is_null());
                unsafe {
                    assert_eq!(objc_send!(event, c"type", () -> u64), 13);
                    assert_eq!(objc_send!(event, c"subtype", () -> i16), subtype);
                }
            }
        });
    }

    fn direct_event(op: u32, code: u32) -> EventData {
        let message = AquaIpcMsg {
            magic: 0,
            op,
            wid: 100,
            pid: 0,
            x: 0,
            y: 0,
            w: code,
            h: 0,
            arg0: 1,
            seq: 0,
            text: [0; 24],
        };
        let point = Point { x: 12.0, y: 34.0 };
        Input::new()
            .build(message, point, 0, false)
            .expect("input event")
    }

    #[test]
    #[allow(unsafe_code)]
    fn direct_events_reach_appkit_with_their_fields() {
        darwin::autorelease_pool(|| unsafe {
            // XKB keycode 38 is the A key.
            let key = appkit_event(&direct_event(OP_KEYBOARD_KEY, 38), 100);
            assert!(!key.is_null());
            assert_eq!(objc_send!(key, c"type", () -> u64), 10);
            assert_eq!(objc_send!(key, c"keyCode", () -> u16), 0);
            assert_eq!(objc_send!(key, c"windowNumber", () -> isize), 100);
            assert!(!objc_send!(key, c"isARepeat", () -> Bool).as_bool());
            let characters = objc_send!(key, c"characters", () -> Raw);
            assert_eq!(cf::read_string(characters).as_deref(), Some("a"));

            let mouse = appkit_event(&direct_event(OP_POINTER_BUTTON, 0x110), 100);
            assert!(!mouse.is_null());
            assert_eq!(objc_send!(mouse, c"type", () -> u64), 1);
            assert_eq!(objc_send!(mouse, c"clickCount", () -> isize), 1);
            assert_eq!(objc_send!(mouse, c"eventNumber", () -> isize), 1);
            assert_eq!(objc_send!(mouse, c"pressure", () -> f32), 1.0);
            assert_eq!(
                objc_send!(mouse, c"locationInWindow", () -> Point),
                Point { x: 12.0, y: 34.0 }
            );
        });
    }
}
