//! The AppKit classes SkyLight messages, and its two method replacements.
//!
//! AppKit is looked up at runtime, so this links without it. Every constructor
//! of a class returns `None` when AppKit is not loaded.

use std::ffi::CStr;
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2::{ClassType, extern_class, extern_methods, msg_send};

use crate::cf;
use crate::coregraphics::EventKind;
use crate::darwin::{Point, Raw};

#[cfg(feature = "link-frameworks")]
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

// NSEventTypeAppKitDefined and its NSEventSubtype values from AppKit's NSEvent.h.
const APPKIT_DEFINED_EVENT: u64 = 13;
const APPLICATION_ACTIVATED: i16 = 1;
const APPLICATION_DEACTIVATED: i16 = 2;

extern_class!(
    /// `NSString`.
    #[unsafe(super(NSObject))]
    #[name = "NSString"]
    struct NsString;
);

extern_class!(
    /// `NSArray`.
    #[unsafe(super(NSObject))]
    #[name = "NSArray"]
    struct NsArray;
);

extern_class!(
    /// `NSDate`.
    #[unsafe(super(NSObject))]
    #[name = "NSDate"]
    struct NsDate;
);

extern_class!(
    /// `NSApplication`.
    #[unsafe(super(NSObject))]
    #[name = "NSApplication"]
    pub struct Application;
);

extern_class!(
    /// `NSWindow`.
    #[unsafe(super(NSObject))]
    #[name = "NSWindow"]
    pub struct Window;
);

extern_class!(
    /// `NSMenu`.
    #[unsafe(super(NSObject))]
    #[name = "NSMenu"]
    pub struct MenuObject;
);

extern_class!(
    /// `NSEvent`.
    #[unsafe(super(NSObject))]
    #[name = "NSEvent"]
    pub struct Event;
);

/// Whether the runtime has loaded a class with this name.
fn loaded(name: &CStr) -> bool {
    AnyClass::get(name).is_some()
}

/// Copy an `NSString`, which is toll-free bridged to `CFString`.
fn text(string: Option<Retained<NsString>>) -> Option<String> {
    let string = string?;
    let pointer = Retained::as_ptr(&string).cast_mut().cast();
    // SAFETY: an NSString is a live CF object while `string` retains it.
    unsafe { cf::read_string(pointer) }
}

fn array_objects(array: Option<Retained<NsArray>>) -> Vec<Retained<Window>> {
    let Some(array) = array else {
        return Vec::new();
    };
    // SAFETY: NSArray answers `count`.
    let count: usize = unsafe { msg_send![&array, count] };
    (0..count)
        .filter_map(|index| {
            // SAFETY: the index is in bounds, and the array holds NSWindows.
            unsafe { msg_send![&array, objectAtIndex: index] }
        })
        .collect()
}

impl Application {
    extern_methods!(
        /// The event being handled.
        #[unsafe(method(currentEvent))]
        pub fn current_event(&self) -> Option<Retained<Event>>;

        /// Whether this is the active application.
        #[unsafe(method(isActive))]
        pub fn is_active(&self) -> bool;

        /// Whether the main event loop is running.
        #[unsafe(method(isRunning))]
        pub fn is_running(&self) -> bool;

        /// The menu bar's menu.
        #[unsafe(method(mainMenu))]
        pub fn main_menu(&self) -> Option<Retained<MenuObject>>;

        /// The window with this window number.
        #[unsafe(method(windowWithWindowNumber:))]
        pub fn window_with_number(&self, number: isize) -> Option<Retained<Window>>;

        /// The window receiving keyboard input.
        #[unsafe(method(keyWindow))]
        pub fn key_window(&self) -> Option<Retained<Window>>;

        /// Send `updateWindows`.
        #[unsafe(method(updateWindows))]
        pub fn update_windows(&self);

        /// Send `deactivate`.
        #[unsafe(method(deactivate))]
        pub fn deactivate(&self);

        /// Send `activateIgnoringOtherApps:`.
        #[unsafe(method(activateIgnoringOtherApps:))]
        pub fn activate_ignoring_other_apps(&self, ignore: bool);

        /// Dispatch an event.
        #[unsafe(method(sendEvent:))]
        pub fn send_event(&self, event: &Event);
    );

    /// `+[NSApplication sharedApplication]`.
    pub fn shared() -> Option<Retained<Self>> {
        if !loaded(c"NSApplication") {
            return None;
        }
        // SAFETY: the class exists and `sharedApplication` returns an NSApplication.
        unsafe { msg_send![Self::class(), sharedApplication] }
    }

    /// The application's windows, front to back.
    pub fn ordered_windows(&self) -> Vec<Retained<Window>> {
        // SAFETY: `orderedWindows` returns an NSArray of NSWindow or nil.
        array_objects(unsafe { msg_send![self, orderedWindows] })
    }
}

impl Window {
    extern_methods!(
        /// Move the window, in bottom-left screen coordinates.
        #[unsafe(method(setFrameOrigin:))]
        pub fn set_frame_origin(&self, origin: Point);

        /// The window server's ID for this window.
        #[unsafe(method(windowNumber))]
        pub fn number(&self) -> isize;

        /// Whether the window is on screen.
        #[unsafe(method(isVisible))]
        pub fn is_visible(&self) -> bool;

        /// Whether the window receives keyboard input.
        #[unsafe(method(isKeyWindow))]
        pub fn is_key(&self) -> bool;

        /// Whether the window accepts keyboard input.
        #[unsafe(method(canBecomeKeyWindow))]
        pub fn can_become_key(&self) -> bool;

        /// Give the window keyboard input.
        #[unsafe(method(makeKeyWindow))]
        pub fn make_key(&self);
    );

    /// The window's title.
    pub fn title(&self) -> Option<String> {
        // SAFETY: `title` returns an NSString or nil.
        text(unsafe { msg_send![self, title] })
    }
}

impl MenuObject {
    /// The menu's title.
    pub fn title(&self) -> Option<String> {
        // SAFETY: `title` returns an NSString or nil.
        text(unsafe { msg_send![self, title] })
    }

    /// The submenus of this menu's items, in order.
    pub fn submenus(&self) -> Vec<Retained<Self>> {
        // SAFETY: NSMenu answers `numberOfItems`.
        let count: isize = unsafe { msg_send![self, numberOfItems] };
        (0..count)
            .filter_map(|index| {
                // SAFETY: the index is in bounds.
                let item: Option<Retained<NSObject>> =
                    unsafe { msg_send![self, itemAtIndex: index] };
                // SAFETY: an NSMenuItem's `submenu` is an NSMenu or nil.
                unsafe { msg_send![&item?, submenu] }
            })
            .collect()
    }

    /// The global `[top, left, bottom, right]` of this menu's title in the menu
    /// bar. Big Sur backs NSMenu with `NSCarbonMenuImpl`.
    pub fn title_bounds(&self) -> Option<[i16; 4]> {
        // SAFETY: `_menuImpl` returns the implementation object or nil.
        let implementation: Option<Retained<NSObject>> = unsafe { msg_send![self, _menuImpl] };
        let implementation = implementation?;
        // SAFETY: `_principalMenuRef` returns a borrowed MenuRef or null.
        let handle: Raw = unsafe { msg_send![&implementation, _principalMenuRef] };
        if handle.is_null() {
            return None;
        }
        // SAFETY: the menu owns the ref and is live here.
        unsafe { crate::hitoolbox::menu_title_bounds(handle) }
    }

    /// Track the menu with its first item at `at`, in bottom-left screen
    /// coordinates, until the user chooses or dismisses it. Returns whether an
    /// item was chosen. Does nothing off the main thread.
    pub fn pop_up(&self, at: Point) -> bool {
        if !crate::darwin::main_thread() {
            return false;
        }
        let none: Option<&AnyObject> = None;
        // SAFETY: a nil item and view position the menu in screen coordinates.
        unsafe { msg_send![self, popUpMenuPositioningItem: none, atLocation: at, inView: none] }
    }
}

/// A retained menu that can be carried to a main run loop block.
pub struct Menu(Retained<MenuObject>);

// SAFETY: retain and release are thread safe, and the only other operation,
// `MenuObject::pop_up`, refuses to run off the main thread.
unsafe impl Send for Menu {}

impl Menu {
    /// The retained menu.
    pub fn get(&self) -> &MenuObject {
        &self.0
    }
}

/// The arguments of `+[NSEvent keyEventWithType:...]` and
/// `+[NSEvent mouseEventWithType:...]` that both share.
#[derive(Clone, Copy, Debug)]
pub struct EventSpec {
    /// The event type.
    pub kind: EventKind,
    /// The location in window coordinates.
    pub location: Point,
    /// The modifier flags.
    pub flags: u64,
    /// The window number.
    pub window: isize,
}

impl Event {
    extern_methods!(
        /// The window number the event belongs to.
        #[unsafe(method(windowNumber))]
        pub fn window_number(&self) -> isize;

        /// The `NSEventType`.
        #[unsafe(method(type))]
        pub fn type_number(&self) -> u64;

        /// The `NSEventSubtype` of an AppKit-defined event.
        #[unsafe(method(subtype))]
        pub fn subtype(&self) -> i16;

        /// The virtual key code of a key event.
        #[unsafe(method(keyCode))]
        pub fn key_code(&self) -> u16;

        /// Whether a key event is a repeat.
        #[unsafe(method(isARepeat))]
        pub fn is_repeat(&self) -> bool;

        /// The click count of a mouse event.
        #[unsafe(method(clickCount))]
        pub fn click_count(&self) -> isize;

        /// The event number of a mouse event.
        #[unsafe(method(eventNumber))]
        pub fn event_number(&self) -> isize;

        /// The pressure of a mouse event.
        #[unsafe(method(pressure))]
        pub fn pressure(&self) -> f32;

        /// The location in window coordinates.
        #[unsafe(method(locationInWindow))]
        pub fn location_in_window(&self) -> Point;
    );

    /// The characters of a key event.
    pub fn characters(&self) -> Option<String> {
        // SAFETY: `characters` returns an NSString for a key event.
        text(unsafe { msg_send![self, characters] })
    }

    fn uptime() -> f64 {
        let Some(class) = AnyClass::get(c"NSProcessInfo") else {
            return 0.0;
        };
        // SAFETY: `processInfo` returns the shared NSProcessInfo.
        let info: Option<Retained<NSObject>> = unsafe { msg_send![class, processInfo] };
        // SAFETY: NSProcessInfo answers `systemUptime` with a double.
        info.map_or(0.0, |info| unsafe { msg_send![&info, systemUptime] })
    }

    /// A key down, key up or modifier event carrying `characters`.
    pub fn key(spec: EventSpec, characters: &[u16], key_code: u16) -> Option<Retained<Self>> {
        if !loaded(c"NSEvent") || !loaded(c"NSString") {
            return None;
        }
        // SAFETY: the pointer and length describe `characters`, which NSString copies.
        let characters: Option<Retained<NsString>> = unsafe {
            msg_send![
                NsString::class(),
                stringWithCharacters: characters.as_ptr(),
                length: characters.len(),
            ]
        };
        let characters = characters?;
        let context: Option<&AnyObject> = None;
        // SAFETY: the argument types follow the AppKit declaration.
        unsafe {
            msg_send![
                Self::class(),
                keyEventWithType: u64::from(u32::from(spec.kind)),
                location: spec.location,
                modifierFlags: spec.flags,
                timestamp: Self::uptime(),
                windowNumber: spec.window,
                context: context,
                characters: &*characters,
                charactersIgnoringModifiers: &*characters,
                isARepeat: false,
                keyCode: key_code,
            ]
        }
    }

    /// A mouse button or motion event.
    pub fn mouse(
        spec: EventSpec,
        event_number: isize,
        click_count: isize,
        pressure: f32,
    ) -> Option<Retained<Self>> {
        if !loaded(c"NSEvent") {
            return None;
        }
        let context: Option<&AnyObject> = None;
        // SAFETY: the argument types follow the AppKit declaration.
        unsafe {
            msg_send![
                Self::class(),
                mouseEventWithType: u64::from(u32::from(spec.kind)),
                location: spec.location,
                modifierFlags: spec.flags,
                timestamp: Self::uptime(),
                windowNumber: spec.window,
                context: context,
                eventNumber: event_number,
                clickCount: click_count,
                pressure: pressure,
            ]
        }
    }

    /// The event WindowServer sends an app when it gains or loses activation.
    pub fn activation(active: bool) -> Option<Retained<Self>> {
        if !loaded(c"NSEvent") {
            return None;
        }
        let subtype = if active {
            APPLICATION_ACTIVATED
        } else {
            APPLICATION_DEACTIVATED
        };
        let context: Option<&AnyObject> = None;
        // SAFETY: the argument types follow the AppKit declaration.
        unsafe {
            msg_send![
                Self::class(),
                otherEventWithType: APPKIT_DEFINED_EVENT,
                location: Point::default(),
                modifierFlags: 0u64,
                timestamp: Self::uptime(),
                windowNumber: 0isize,
                context: context,
                subtype: subtype,
                data1: 0isize,
                data2: 0isize,
            ]
        }
    }
}

unsafe extern "C" {
    fn a4d_open_application_event() -> i32;
}

/// Deliver the open-application AppleEvent to this process and return its
/// `OSStatus`, or -1 if it could not be built. Call on the main thread.
pub fn send_open_application_event() -> i32 {
    // SAFETY: the SDK adapter owns the Carbon AppleEvent records and frees the reply.
    unsafe { a4d_open_application_event() }
}

/// Replace a live class method with an implementation of the same ABI.
///
/// # Safety
/// `implementation` must have the method's calling signature and stay valid for
/// the rest of the process.
unsafe fn replace_method(class: &CStr, method: &CStr, implementation: Imp) -> Option<Imp> {
    let method = AnyClass::get(class)?.instance_method(Sel::register(method))?;
    // SAFETY: the caller guarantees the signature and lifetime.
    Some(unsafe { method.set_implementation(implementation) })
}

/// Decides what happens to a status item's menu. Returns `false` to let AppKit
/// show it.
pub type StatusMenuHandler = fn(Menu) -> bool;

static STATUS_HANDLER: OnceLock<StatusMenuHandler> = OnceLock::new();
static STATUS_ORIGINAL: OnceLock<Imp> = OnceLock::new();

type PopUp = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut MenuObject);

unsafe extern "C-unwind" fn status_menu(
    item: *mut AnyObject,
    selector: Sel,
    menu: *mut MenuObject,
) {
    // SAFETY: AppKit passes a live NSMenu or nil.
    let retained = unsafe { Retained::retain(menu) };
    let handled = match (retained, STATUS_HANDLER.get()) {
        (Some(menu), Some(handler)) => handler(Menu(menu)),
        _ => false,
    };
    if !handled && let Some(original) = STATUS_ORIGINAL.get() {
        // SAFETY: this is the implementation replaced for this selector.
        let original = unsafe { std::mem::transmute::<Imp, PopUp>(*original) };
        // SAFETY: the arguments are the ones AppKit passed.
        unsafe { original(item, selector, menu) };
    }
}

/// Route `-[NSStatusItem popUpStatusItemMenu:]` through `handler`. Only the first
/// successful call installs. Call on the main thread.
///
/// Big Sur's method takes one `NSMenu *` and returns void.
pub fn hook_status_menu(handler: StatusMenuHandler) {
    if STATUS_ORIGINAL.get().is_some() {
        return;
    }
    let _ = STATUS_HANDLER.set(handler);
    // SAFETY: `Imp` erases the signature; AppKit calls it with this one.
    let implementation = unsafe { std::mem::transmute::<PopUp, Imp>(status_menu) };
    // SAFETY: `status_menu` has the method's x86_64 signature and is a static function.
    let original =
        unsafe { replace_method(c"NSStatusItem", c"popUpStatusItemMenu:", implementation) };
    if let Some(original) = original {
        let _ = STATUS_ORIGINAL.set(original);
    }
}

/// The arguments of one `nextEventMatchingMask:untilDate:inMode:dequeue:` call.
pub struct EventQuery {
    /// The `NSEventMask` of wanted events.
    pub mask: u64,
    /// Whether to remove the returned event from the queue.
    pub dequeue: bool,
    until: *mut NsDate,
    mode: Raw,
}

impl EventQuery {
    /// Seconds left until the caller's date. A nil date means don't wait.
    pub fn remaining(&self) -> f64 {
        if self.until.is_null() {
            return 0.0;
        }
        // SAFETY: AppKit passes a live NSDate, which answers this with a double.
        unsafe { msg_send![self.until, timeIntervalSinceNow] }
    }

    /// Run the caller's run loop mode for up to `seconds`.
    pub fn run_mode(&self, seconds: f64) {
        // SAFETY: the mode is the NSString the caller passed, toll-free bridged.
        unsafe { cf::run_mode(self.mode, seconds) };
    }
}

/// Answers an event query, or returns `None` to let AppKit answer it.
pub type NextEventHandler = fn(&EventQuery) -> Option<Option<Retained<Event>>>;

static NEXT_HANDLER: OnceLock<NextEventHandler> = OnceLock::new();
static NEXT_ORIGINAL: OnceLock<Imp> = OnceLock::new();

type NextEvent =
    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, u64, *mut NsDate, Raw, Bool) -> *mut Event;

unsafe extern "C-unwind" fn next_event(
    app: *mut AnyObject,
    selector: Sel,
    mask: u64,
    until: *mut NsDate,
    mode: Raw,
    dequeue: Bool,
) -> *mut Event {
    let query = EventQuery {
        mask,
        dequeue: dequeue.as_bool(),
        until,
        mode,
    };
    if let Some(event) = NEXT_HANDLER.get().and_then(|handler| handler(&query)) {
        return event.map_or(std::ptr::null_mut(), Retained::autorelease_return);
    }
    let Some(original) = NEXT_ORIGINAL.get() else {
        return std::ptr::null_mut();
    };
    // SAFETY: this is the implementation replaced for this selector.
    let original = unsafe { std::mem::transmute::<Imp, NextEvent>(*original) };
    // SAFETY: the arguments are the ones AppKit passed.
    unsafe { original(app, selector, mask, until, mode, dequeue) }
}

/// Route `-[NSApplication nextEventMatchingMask:untilDate:inMode:dequeue:]`
/// through `handler`. Only the first successful call installs. Call on the main
/// thread. Returns whether the method is replaced.
pub fn hook_next_event(handler: NextEventHandler) -> bool {
    if NEXT_ORIGINAL.get().is_some() {
        return true;
    }
    let _ = NEXT_HANDLER.set(handler);
    // SAFETY: `Imp` erases the signature; AppKit calls it with this one.
    let implementation = unsafe { std::mem::transmute::<NextEvent, Imp>(next_event) };
    // SAFETY: `next_event` has the method's x86_64 signature and is a static function.
    let original = unsafe {
        replace_method(
            c"NSApplication",
            c"nextEventMatchingMask:untilDate:inMode:dequeue:",
            implementation,
        )
    };
    original.is_some_and(|original| NEXT_ORIGINAL.set(original).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::darwin::autorelease_pool;

    #[test]
    fn activation_events_are_appkit_defined() {
        autorelease_pool(|| {
            for (active, expected) in [(true, 1), (false, 2)] {
                let event = Event::activation(active).expect("event");
                assert_eq!((event.type_number(), event.subtype()), (13, expected));
            }
        });
    }

    #[test]
    fn key_and_mouse_events_keep_their_fields() {
        autorelease_pool(|| {
            let spec = EventSpec {
                kind: EventKind::KeyDown,
                location: Point { x: 12.0, y: 34.0 },
                flags: 0,
                window: 100,
            };
            let key = Event::key(spec, &[u16::from(b'a')], 0).expect("key event");
            assert_eq!(
                (key.type_number(), key.key_code(), key.window_number()),
                (10, 0, 100)
            );
            assert!(!key.is_repeat());
            assert_eq!(key.characters().as_deref(), Some("a"));

            let spec = EventSpec {
                kind: EventKind::LeftMouseDown,
                ..spec
            };
            let mouse = Event::mouse(spec, 1, 1, 1.0).expect("mouse event");
            assert_eq!(
                (
                    mouse.type_number(),
                    mouse.click_count(),
                    mouse.event_number()
                ),
                (1, 1, 1)
            );
            assert_eq!(mouse.pressure(), 1.0);
            assert_eq!(mouse.location_in_window(), Point { x: 12.0, y: 34.0 });
        });
    }
}
