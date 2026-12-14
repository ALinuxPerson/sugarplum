//! The AppKit classes SkyLight messages, and its two method replacements.
//!
//! AppKit is looked up at runtime, so this links without it. Every constructor
//! of a class returns `None` when AppKit is not loaded.

use std::ffi::CStr;
use std::sync::OnceLock;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, Sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventSubtype, NSEventType, NSMenu, NSWindow,
};
use objc2_foundation::{NSDate, NSProcessInfo, NSString};

use crate::cf;
use crate::coregraphics::EventKind;
use crate::darwin::{Point, Raw};

#[cfg(feature = "link-frameworks")]
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// The running AppKit application.
pub struct Application(Retained<NSApplication>);

/// A window owned by the application.
pub struct Window(Retained<NSWindow>);

/// A retained AppKit menu.
pub struct MenuObject(Retained<NSMenu>);

/// A retained AppKit event.
#[derive(Clone)]
pub struct Event(Retained<NSEvent>);

impl Application {
    /// Look up AppKit without introducing a class reference at link time.
    pub fn shared() -> Option<Self> {
        let class = AnyClass::get(c"NSApplication")?;
        // SAFETY: sharedApplication returns the NSApplication singleton.
        let app: Option<Retained<NSApplication>> = unsafe { msg_send![class, sharedApplication] };
        app.map(Self)
    }

    /// The event being handled.
    pub fn current_event(&self) -> Option<Event> {
        self.0.currentEvent().map(Event)
    }

    /// The application's main menu.
    pub fn main_menu(&self) -> Option<MenuObject> {
        self.0.mainMenu().map(MenuObject)
    }

    /// Deliver an event to AppKit.
    pub fn send_event(&self, event: &Event) {
        self.0.sendEvent(&event.0);
    }

    /// Whether this application is active.
    pub fn is_active(&self) -> bool {
        self.0.isActive()
    }

    /// Whether its event loop is running.
    pub fn is_running(&self) -> bool {
        self.0.isRunning()
    }

    /// Find a window by its server ID.
    pub fn window_with_number(&self, number: isize) -> Option<Window> {
        self.0.windowWithWindowNumber(number).map(Window)
    }

    /// The window receiving keyboard input.
    pub fn key_window(&self) -> Option<Window> {
        self.0.keyWindow().map(Window)
    }

    /// Update all windows.
    pub fn update_windows(&self) {
        self.0.updateWindows();
    }

    /// Deactivate the application.
    pub fn deactivate(&self) {
        self.0.deactivate();
    }

    /// Activate using Big Sur's API.
    #[allow(deprecated)]
    pub fn activate_ignoring_other_apps(&self, ignore: bool) {
        self.0.activateIgnoringOtherApps(ignore);
    }

    /// The application's windows, front to back.
    pub fn ordered_windows(&self) -> Vec<Window> {
        self.0
            .orderedWindows()
            .to_vec()
            .into_iter()
            .map(Window)
            .collect()
    }
}

impl Window {
    /// Move the window in bottom-left screen coordinates.
    pub fn set_frame_origin(&self, origin: Point) {
        self.0.setFrameOrigin(origin);
    }

    /// The window server's ID for this window.
    pub fn number(&self) -> isize {
        self.0.windowNumber()
    }

    /// Whether the window is on screen.
    pub fn is_visible(&self) -> bool {
        self.0.isVisible()
    }

    /// Whether the window receives keyboard input.
    pub fn is_key(&self) -> bool {
        self.0.isKeyWindow()
    }

    /// Whether the window accepts keyboard input.
    pub fn can_become_key(&self) -> bool {
        self.0.canBecomeKeyWindow()
    }

    /// Give the window keyboard input.
    pub fn make_key(&self) {
        self.0.makeKeyWindow();
    }

    /// The window's title, including untitled windows returning nil.
    pub fn title(&self) -> Option<String> {
        // SAFETY: title returns an NSString or nil.
        let title: Option<Retained<NSString>> = unsafe { msg_send![&self.0, title] };
        title.map(|title| title.to_string())
    }
}

impl MenuObject {
    /// The menu's title.
    pub fn title(&self) -> String {
        self.0.title().to_string()
    }

    /// The submenus of this menu's items, in order.
    pub fn submenus(&self) -> Vec<Self> {
        (0..self.0.numberOfItems())
            .filter_map(|index| self.0.itemAtIndex(index)?.submenu().map(Self))
            .collect()
    }

    /// The global `[top, left, bottom, right]` of this menu's title in the menu
    /// bar. Big Sur backs NSMenu with `NSCarbonMenuImpl`.
    pub fn title_bounds(&self) -> Option<[i16; 4]> {
        // SAFETY: `_menuImpl` returns the implementation object or nil.
        let implementation: Option<Retained<NSObject>> = unsafe { msg_send![&self.0, _menuImpl] };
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
        self.0
            .popUpMenuPositioningItem_atLocation_inView(None, at, None)
    }
}

/// A retained menu that can be carried to a main run loop block.
pub struct Menu(MenuObject);

// SAFETY: retain and release are thread safe, and the only other operation,
// `MenuObject::pop_up`, refuses to run off the main thread.
unsafe impl Send for Menu {}

impl Menu {
    /// The retained menu.
    pub const fn get(&self) -> &MenuObject {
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
    /// The window number the event belongs to.
    pub fn window_number(&self) -> isize {
        self.0.windowNumber()
    }

    /// The event type number.
    pub fn type_number(&self) -> u64 {
        self.0.r#type().0 as u64
    }

    /// The virtual key code of a key event.
    pub fn key_code(&self) -> u16 {
        self.0.keyCode()
    }

    /// Whether a key event is a repeat.
    pub fn is_repeat(&self) -> bool {
        self.0.isARepeat()
    }

    /// The characters of a key event.
    pub fn characters(&self) -> Option<String> {
        self.0.characters().map(|text| text.to_string())
    }

    /// The click count of a mouse event.
    pub fn click_count(&self) -> isize {
        self.0.clickCount()
    }

    /// The event number of a mouse event.
    pub fn event_number(&self) -> isize {
        self.0.eventNumber()
    }

    /// The pressure of a mouse event.
    pub fn pressure(&self) -> f32 {
        self.0.pressure()
    }

    /// The location in window coordinates.
    pub fn location_in_window(&self) -> Point {
        self.0.locationInWindow()
    }

    fn uptime() -> f64 {
        if AnyClass::get(c"NSProcessInfo").is_none() {
            return 0.0;
        }
        NSProcessInfo::processInfo().systemUptime()
    }

    /// A key down, key up or modifier event carrying UTF-16 characters.
    pub fn key(spec: EventSpec, characters: &[u16], key_code: u16) -> Option<Self> {
        AnyClass::get(c"NSEvent")?;
        AnyClass::get(c"NSString")?;
        // SAFETY: the slice provides exactly this many UTF-16 units, copied by NSString.
        let text = unsafe {
            NSString::stringWithCharacters_length(
                std::ptr::NonNull::from(characters).cast(),
                characters.len(),
            )
        };
        NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
            NSEventType(u32::from(spec.kind) as usize), spec.location, NSEventModifierFlags(spec.flags as usize),
            Self::uptime(), spec.window, None, &text, &text, false, key_code,
        ).map(Self)
    }

    /// A mouse button or motion event.
    pub fn mouse(
        spec: EventSpec,
        event_number: isize,
        click_count: isize,
        pressure: f32,
    ) -> Option<Self> {
        AnyClass::get(c"NSEvent")?;
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            NSEventType(u32::from(spec.kind) as usize), spec.location, NSEventModifierFlags(spec.flags as usize),
            Self::uptime(), spec.window, None, event_number, click_count, pressure,
        ).map(Self)
    }

    /// The event WindowServer sends an app when it gains or loses activation.
    pub fn activation(active: bool) -> Option<Self> {
        AnyClass::get(c"NSEvent")?;
        let subtype = if active {
            NSEventSubtype::ApplicationActivated
        } else {
            NSEventSubtype::ApplicationDeactivated
        };
        NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::AppKitDefined, Point::default(), NSEventModifierFlags::empty(),
            Self::uptime(), 0, None, subtype.0, 0, 0,
        ).map(Self)
    }
}

unsafe extern "C" {
    fn sugarplum_open_application_event() -> i32;
}

/// Deliver the open-application AppleEvent to this process and return its
/// `OSStatus`, or -1 if it could not be built. Call on the main thread.
pub fn send_open_application_event() -> i32 {
    // SAFETY: the SDK adapter owns the Carbon AppleEvent records and frees the reply.
    unsafe { sugarplum_open_application_event() }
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
pub type StatusMenuHandler = Box<dyn Fn(Menu) -> bool + Send + Sync>;

static STATUS_HANDLER: OnceLock<StatusMenuHandler> = OnceLock::new();
static STATUS_ORIGINAL: OnceLock<Imp> = OnceLock::new();

type PopUp = unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut NSMenu);

unsafe extern "C-unwind" fn status_menu(item: *mut AnyObject, selector: Sel, menu: *mut NSMenu) {
    // SAFETY: AppKit passes a live NSMenu or nil.
    let retained = unsafe { Retained::retain(menu) };
    let handled = match (retained, STATUS_HANDLER.get()) {
        (Some(menu), Some(handler)) => handler(Menu(MenuObject(menu))),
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
pub fn hook_status_menu(handler: impl Fn(Menu) -> bool + Send + Sync + 'static) {
    if STATUS_ORIGINAL.get().is_some() {
        return;
    }
    let _ = STATUS_HANDLER.set(Box::new(handler));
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
    until: *mut NSDate,
    mode: Raw,
}

impl EventQuery {
    /// Seconds left until the caller's date. A nil date means don't wait.
    pub fn remaining(&self) -> f64 {
        if self.until.is_null() {
            return 0.0;
        }
        // SAFETY: AppKit passes a live NSDate, which answers this with a double.
        unsafe { &*self.until }.timeIntervalSinceNow()
    }

    /// Run the caller's run loop mode for up to `seconds`.
    pub fn run_mode(&self, seconds: f64) {
        // SAFETY: the mode is the NSString the caller passed, toll-free bridged.
        unsafe { cf::run_mode(self.mode, seconds) };
    }
}

/// Answers an event query, or returns `None` to let AppKit answer it.
pub type NextEventHandler = fn(&EventQuery) -> Option<Option<Event>>;

static NEXT_HANDLER: OnceLock<NextEventHandler> = OnceLock::new();
static NEXT_ORIGINAL: OnceLock<Imp> = OnceLock::new();

type NextEvent =
    unsafe extern "C-unwind" fn(*mut AnyObject, Sel, u64, *mut NSDate, Raw, Bool) -> *mut NSEvent;

unsafe extern "C-unwind" fn next_event(
    app: *mut AnyObject,
    selector: Sel,
    mask: u64,
    until: *mut NSDate,
    mode: Raw,
    dequeue: Bool,
) -> *mut NSEvent {
    let query = EventQuery {
        mask,
        dequeue: dequeue.as_bool(),
        until,
        mode,
    };
    if let Some(event) = NEXT_HANDLER.get().and_then(|handler| handler(&query)) {
        return event.map_or(std::ptr::null_mut(), |event| {
            Retained::autorelease_return(event.0)
        });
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
                assert_eq!((event.type_number(), event.0.subtype().0), (13, expected));
            }
        });
    }

    #[test]
    fn key_characters_preserve_utf16_code_units() {
        autorelease_pool(|| {
            let spec = EventSpec {
                kind: EventKind::KeyDown,
                location: Point::default(),
                flags: 0,
                window: 100,
            };
            for text in ["", "ß", "𝄞", "e\u{301}"] {
                let units: Vec<_> = text.encode_utf16().collect();
                let event = Event::key(spec, &units, 0).expect("key event");
                assert_eq!(event.characters().as_deref(), Some(text));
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
