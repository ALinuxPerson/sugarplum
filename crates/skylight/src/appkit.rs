//! AppKit scheduling, activation, and the direct input compatibility path.

use crate::{input::EventData, runtime, window};
use a4d_sys::{cf, darwin, objc};
use darwin::{Point, Raw};
use objc::Object;
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ptr::null_mut;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use sugarplum_models::{WindowId, WindowLevel};

// AppKit classes are looked up at runtime, so this links without AppKit and
// every message tolerates a nil receiver.
type Id = *mut AnyObject;

static REPAINT_PENDING: AtomicBool = AtomicBool::new(false);
static ORIGINAL_NEXT_EVENT: OnceLock<Imp> = OnceLock::new();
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
    static STATUS_TRACKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MENU_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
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

pub(crate) fn tracking_title(title: &str) -> bool {
    MENU_TITLE.with_borrow(|current| current.as_deref() == Some(title))
}

pub(crate) fn tracking_status() -> bool {
    STATUS_TRACKING.get()
}

#[allow(unsafe_code)]
pub(crate) fn place_status(id: WindowId, origin: Point) {
    // Main run loop only. NSApplication returns a borrowed NSWindow.
    // -setFrameOrigin: takes a CGPoint in bottom-left screen coordinates.
    unsafe {
        let window: Id = msg_send![application(), windowWithWindowNumber: id.0 as isize];
        tracing::info!(
            id = id.0,
            ?origin,
            found = !window.is_null(),
            "placing status window"
        );
        if !window.is_null() {
            let _: () = msg_send![window, setFrameOrigin: origin];
        }
    }
}

static STATUS_POPUP: OnceLock<Option<Imp>> = OnceLock::new();

#[allow(unsafe_code)]
pub(crate) fn install_status_menu() {
    STATUS_POPUP.get_or_init(|| {
        // Big Sur NSStatusItem's -popUpStatusItemMenu: takes one NSMenu*
        // and returns void. Install only after a sorted item registers.
        unsafe {
            objc::replace_method(
                c"NSStatusItem",
                c"popUpStatusItemMenu:",
                std::mem::transmute::<*const (), Imp>(status_menu as *const ()),
            )
        }
    });
}

#[allow(unsafe_code)]
unsafe extern "C-unwind" fn status_menu(item: Id, selector: Sel, menu: Id) {
    // AppKit invokes this on the main thread during mouseDown:. Its native
    // placement uses status-bar metrics that our display doesn't provide.
    unsafe {
        let event: Id = msg_send![application(), currentEvent];
        let id: isize = msg_send![event, windowNumber];
        if id > 0
            && window::level(WindowId(id as u32)) == WindowLevel::STATUS
            && let Some(menu) = Object::retain(menu.cast())
        {
            let rect = window::cached_bounds(WindowId(id as u32));
            let at = Point {
                x: rect.origin.x,
                y: f64::from(runtime::display_config().height) - rect.origin.y - rect.size.height,
            };
            runtime::on_main(
                move || {
                    let menu: Id = menu.as_raw().cast();
                    let previous = STATUS_TRACKING.replace(true);
                    popup(menu, at);
                    STATUS_TRACKING.set(previous);
                },
                false,
            );
        } else if let Some(Some(original)) = STATUS_POPUP.get() {
            type Popup = unsafe extern "C-unwind" fn(Id, Sel, Id);
            std::mem::transmute::<Imp, Popup>(*original)(item, selector, menu);
        }
    }
}

#[allow(unsafe_code)]
unsafe fn popup(menu: Id, at: Point) {
    // Both callers supply a live NSMenu on the main run loop.
    unsafe {
        let nil: Id = null_mut();
        let title: Id = msg_send![menu, title];
        let previous = MENU_TITLE.replace(cf::read_string(title.cast()));
        let choice: bool =
            msg_send![menu, popUpMenuPositioningItem: nil, atLocation: at, inView: nil];
        MENU_TITLE.set(previous);
        tracing::debug!(choice, "menu selection");
        schedule_repaint();
    }
}

#[allow(unsafe_code)]
pub(crate) fn track_menu(point: Point) {
    // Called on the main run loop. Big Sur backs NSMenu with NSCarbonMenuImpl.
    // HIToolbox _GetMenuTitleBounds (0x7fff28a2e127) takes the current bar
    // (NULL), a borrowed MenuRef and a QuickDraw Rect in global coordinates.
    type Bounds = unsafe extern "C" fn(Raw, Raw, *mut [i16; 4]) -> i32;
    unsafe {
        let Some(bounds) = a4d_sys::darwin_fn!(c"_GetMenuTitleBounds", Bounds) else {
            return;
        };
        let app = application();
        if app.is_null() {
            return;
        }
        let active: bool = msg_send![app, isActive];
        if !active {
            return;
        }
        let bar: Id = msg_send![app, mainMenu];
        if bar.is_null() {
            return;
        }
        let count: isize = msg_send![bar, numberOfItems];

        for index in 0..count {
            let item: Id = msg_send![bar, itemAtIndex: index];
            let menu: Id = msg_send![item, submenu];
            if menu.is_null() {
                continue;
            }
            let implementation: Id = msg_send![menu, _menuImpl];
            if implementation.is_null() {
                continue;
            }
            let handle: Raw = msg_send![implementation, _principalMenuRef];
            if handle.is_null() {
                continue;
            }
            let mut rect = [0i16; 4];
            let status = bounds(null_mut(), handle, &mut rect);
            let [top, left, bottom, right] = rect;
            if status == 0
                && (left..right).contains(&(point.x as i16))
                && (top..bottom).contains(&(point.y as i16))
            {
                // NSMenu takes a bottom-left screen point with a nil view.
                let at = Point {
                    x: left.into(),
                    y: f64::from(runtime::display_config().height) - f64::from(bottom),
                };
                popup(menu, at);
                break;
            }
        }
    }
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
    let app = application();
    unsafe {
        if !app.is_null() {
            let () = msg_send![app, updateWindows];
        }
        if let Some(transaction) = AnyClass::get(c"CATransaction") {
            let () = msg_send![transaction, flush];
        }
    }
    window::repaint();
}

#[allow(unsafe_code)]
fn application() -> Id {
    AnyClass::get(c"NSApplication").map_or(null_mut(), |class| unsafe {
        msg_send![class, sharedApplication]
    })
}

#[allow(unsafe_code)]
fn uptime() -> f64 {
    let Some(class) = AnyClass::get(c"NSProcessInfo") else {
        return 0.0;
    };
    unsafe {
        let info: Id = msg_send![class, processInfo];
        msg_send![info, systemUptime]
    }
}

#[allow(unsafe_code)]
fn appkit_event(data: &EventData, id: isize) -> Id {
    let (Some(class), Some(string)) = (AnyClass::get(c"NSEvent"), AnyClass::get(c"NSString"))
    else {
        return null_mut();
    };
    let kind = u64::from(data.kind);
    let point = data.window_location;
    let flags = data.flags;
    let timestamp = uptime();
    let context: Id = null_mut();
    unsafe {
        if matches!(kind, 10..=12) {
            let text = data.unicode();
            let characters: Id = msg_send![
                string,
                stringWithCharacters: text.as_ptr(),
                length: text.len(),
            ];
            msg_send![
                class,
                keyEventWithType: kind,
                location: point,
                modifierFlags: flags,
                timestamp: timestamp,
                windowNumber: id,
                context: context,
                characters: characters,
                charactersIgnoringModifiers: characters,
                isARepeat: false,
                keyCode: data.integer(9) as u16,
            ]
        } else {
            msg_send![
                class,
                mouseEventWithType: kind,
                location: point,
                modifierFlags: flags,
                timestamp: timestamp,
                windowNumber: id,
                context: context,
                eventNumber: data.integer(0) as isize,
                clickCount: data.integer(1) as isize,
                pressure: data.double(2) as f32,
            ]
        }
    }
}

#[allow(unsafe_code)]
pub fn deliver(data: &EventData, id: WindowId) -> bool {
    let app = application();
    if app.is_null() {
        return false;
    }
    let id = id.0 as isize;
    unsafe {
        let window: Id = msg_send![app, windowWithWindowNumber: id];
        let running: bool = msg_send![app, isRunning];
        if window.is_null() || !running {
            return false;
        }
        let event = appkit_event(data, id);
        if event.is_null() {
            return false;
        }
        if matches!(data.kind, 1 | 10) {
            let visible: bool = msg_send![window, isVisible];
            let key: bool = msg_send![window, isKeyWindow];
            if visible && !key {
                let () = msg_send![window, makeKeyWindow];
            }
        }
        send_direct(app, event, data.kind, id);
    }
    true
}

#[allow(unsafe_code)]
unsafe fn send_direct(app: Id, event: Id, kind: u32, id: isize) {
    if matches!(kind, 1 | 3) {
        ORIGINAL_NEXT_EVENT.get_or_init(|| {
            // The selector signature is the AppKit x86_64 API reproduced in
            // next_event below. Installation is serialized on the main thread.
            unsafe {
                objc::replace_method(
                    c"NSApplication",
                    c"nextEventMatchingMask:untilDate:inMode:dequeue:",
                    std::mem::transmute::<*const (), Imp>(next_event as *const ()),
                )
            }
            .expect("NSApplication nextEventMatchingMask method")
        });
        if TRACKING.with(|tracking| tracking.borrow().window == 0) {
            TRACKING.with(|tracking| tracking.borrow_mut().window = id);
            let () = unsafe { msg_send![app, sendEvent: event] };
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
        if let Some(event) = unsafe { Object::retain(event.cast()) } {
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
    let () = unsafe { msg_send![app, sendEvent: event] };
}

fn take_tracking_event(mask: u64, dequeue: bool) -> Id {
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
                .map_or(null_mut(), |(_, event)| event.autorelease().cast())
        } else {
            tracking.events[index].1.as_raw().cast()
        }
    })
}

#[allow(unsafe_code)]
unsafe extern "C-unwind" fn next_event(
    app: Id,
    selector: Sel,
    mask: u64,
    until: Id,
    mode: Id,
    dequeue: Bool,
) -> Id {
    if mask & TRACKING_MASK == 0 || TRACKING.with(|tracking| tracking.borrow().window == 0) {
        type NextEvent = unsafe extern "C-unwind" fn(Id, Sel, u64, Id, Id, Bool) -> Id;
        let Some(original) = ORIGINAL_NEXT_EVENT.get() else {
            return null_mut();
        };
        let original = unsafe { std::mem::transmute::<Imp, NextEvent>(*original) };
        return unsafe { original(app, selector, mask, until, mode, dequeue) };
    }
    let event = take_tracking_event(mask, dequeue.as_bool());
    if !event.is_null() {
        return event;
    }
    // A nil date means don't wait.
    let remaining: f64 = if until.is_null() {
        0.0
    } else {
        unsafe { msg_send![until, timeIntervalSinceNow] }
    };
    let timeout = remaining.min(5.0);
    if timeout > 0.0 {
        // An NSCell enters a nested event loop while handling mouse-down.
        // Let the run loop consume the compositor's matching drag or release.
        TRACKING.with(|tracking| tracking.borrow_mut().polling = true);
        unsafe { cf::run_mode(mode.cast(), timeout) };
        TRACKING.with(|tracking| tracking.borrow_mut().polling = false);
    }
    take_tracking_event(mask, dequeue.as_bool())
}

/// The event WindowServer sends an app when it gains or loses activation.
#[allow(unsafe_code)]
fn activation_event(active: bool) -> Id {
    let Some(class) = AnyClass::get(c"NSEvent") else {
        return null_mut();
    };
    let subtype = if active {
        APPLICATION_ACTIVATED
    } else {
        APPLICATION_DEACTIVATED
    };
    let context: Id = null_mut();
    unsafe {
        msg_send![
            class,
            otherEventWithType: APPKIT_DEFINED_EVENT,
            location: Point::default(),
            modifierFlags: 0u64,
            timestamp: uptime(),
            windowNumber: 0isize,
            context: context,
            subtype: subtype,
            data1: 0isize,
            data2: 0isize,
        ]
    }
}

#[allow(unsafe_code)]
pub fn activate(active: bool) {
    let app = application();
    if app.is_null() {
        return;
    }
    unsafe {
        // AppKit consults the menu bar owner while handling activation.
        if active {
            let status = set_current_front();
            tracing::info!(?status, "reported front app to Apple launchservicesd");
        }
        let previous: bool = msg_send![app, isActive];
        tracing::info!(requested = active, before = previous, "app activation");
        if std::env::var_os("A4D_SKYLIGHT_ACTIVATION_MODE").is_some_and(|mode| mode == "api") {
            if active {
                let () = msg_send![app, activateIgnoringOtherApps: true];
            } else {
                let () = msg_send![app, deactivate];
            }
        } else if active != previous {
            let () = msg_send![app, sendEvent: activation_event(active)];
        }
        if active {
            let window: Id = msg_send![app, keyWindow];
            if window.is_null() {
                focus_first_window(app);
            }
        }
        let window: Id = msg_send![app, keyWindow];
        // A deactivated app has no key window, which logs as 0.
        let key_window: isize = if window.is_null() {
            0
        } else {
            msg_send![window, windowNumber]
        };
        let now_active: bool = msg_send![app, isActive];
        tracing::info!(active = now_active, key_window, "app activation complete");
    }
    schedule_repaint();
}

#[allow(unsafe_code)]
unsafe fn focus_first_window(app: Id) {
    unsafe {
        let windows: Id = msg_send![app, orderedWindows];
        if windows.is_null() {
            return;
        }
        let count: usize = msg_send![windows, count];
        let menubar = cf::string("Menubar");
        let menubar: Id = menubar.as_raw().cast();
        for index in 0..count {
            let window: Id = msg_send![windows, objectAtIndex: index];
            let visible: bool = msg_send![window, isVisible];
            let can_be_key: bool = msg_send![window, canBecomeKeyWindow];
            if !visible || !can_be_key {
                continue;
            }
            let title: Id = msg_send![window, title];
            // A window without a title isn't the menu bar.
            let is_menubar: bool = !title.is_null() && msg_send![title, isEqualToString: menubar];
            if !is_menubar {
                let () = msg_send![window, makeKeyWindow];
                break;
            }
        }
    }
}

/// Report this process as frontmost in the default LaunchServices session.
#[allow(unsafe_code)]
pub fn set_current_front() -> Option<i32> {
    type CurrentApplicationAsn = unsafe extern "C" fn() -> Raw;
    type SetFrontApplication = unsafe extern "C" fn(i32, Raw, Raw) -> i32;
    let current = darwin::symbol(c"_LSGetCurrentApplicationASN")?;
    let set = darwin::symbol(c"_LSSetFrontApplication")?;
    // Big Sur x86_64 signatures from the cache. The borrowed ASN is used
    // synchronously and -2 selects kLSDefaultSessionID.
    unsafe {
        let current: CurrentApplicationAsn = std::mem::transmute(current.as_ptr());
        let set: SetFrontApplication = std::mem::transmute(set.as_ptr());
        let asn = current();
        (!asn.is_null()).then(|| set(-2, asn, null_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Input;
    use sugarplum_models::{DesktopPoint, InputSnapshot, Modifiers, MouseButton, XkbKeycode};
    use sugarplum_protocol::{InputAction, InputEvent};

    // The tests message real AppKit classes, which production code finds at
    // runtime in the host app. An empty block is enough to load the framework.
    #[allow(unsafe_code)]
    #[link(name = "AppKit", kind = "framework")]
    unsafe extern "C" {}

    #[test]
    #[allow(unsafe_code)]
    fn activation_events_are_appkit_defined() {
        darwin::autorelease_pool(|| {
            for (active, expected) in [(true, 1), (false, 2)] {
                let event = activation_event(active);
                assert!(!event.is_null());
                unsafe {
                    let kind: u64 = msg_send![event, type];
                    let subtype: i16 = msg_send![event, subtype];
                    assert_eq!((kind, subtype), (13, expected));
                }
            }
        });
    }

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
            .build(input, point, false)
            .expect("input event")
    }

    #[test]
    #[allow(unsafe_code)]
    fn direct_events_reach_appkit_with_their_fields() {
        darwin::autorelease_pool(|| unsafe {
            // XKB keycode 38 is the A key.
            let key = appkit_event(
                &direct_event(InputAction::Key {
                    code: XkbKeycode(38),
                    down: true,
                }),
                100,
            );
            assert!(!key.is_null());
            let kind: u64 = msg_send![key, type];
            let code: u16 = msg_send![key, keyCode];
            let window: isize = msg_send![key, windowNumber];
            let repeat: bool = msg_send![key, isARepeat];
            assert_eq!((kind, code, window, repeat), (10, 0, 100, false));
            let characters: Id = msg_send![key, characters];
            assert_eq!(cf::read_string(characters.cast()).as_deref(), Some("a"));

            let mouse = appkit_event(
                &direct_event(InputAction::Button {
                    button: MouseButton::Left,
                    down: true,
                }),
                100,
            );
            assert!(!mouse.is_null());
            let kind: u64 = msg_send![mouse, type];
            let clicks: isize = msg_send![mouse, clickCount];
            let number: isize = msg_send![mouse, eventNumber];
            let pressure: f32 = msg_send![mouse, pressure];
            assert_eq!((kind, clicks, number, pressure), (1, 1, 1, 1.0));
            let location: Point = msg_send![mouse, locationInWindow];
            assert_eq!(location, Point { x: 12.0, y: 34.0 });
        });
    }
}
