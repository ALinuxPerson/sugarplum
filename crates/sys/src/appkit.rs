//! The AppKit classes SkyLight messages.
//!
//! AppKit is looked up at runtime, so this links without it. Every constructor
//! of a class returns `None` when AppKit is not loaded.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventSubtype, NSEventType, NSWindow,
};
use objc2_foundation::{NSProcessInfo, NSString};

use crate::darwin::Point;

#[cfg(feature = "link-frameworks")]
#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

/// The running AppKit application.
pub struct Application(Retained<NSApplication>);

/// A window owned by the application.
pub struct Window(Retained<NSWindow>);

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

    /// Deliver an event to AppKit.
    pub fn send_event(&self, event: &Event) {
        self.0.sendEvent(&event.0);
    }

    /// Whether this application is active.
    pub fn is_active(&self) -> bool {
        self.0.isActive()
    }

    /// Find a window by its server ID.
    pub fn window_with_number(&self, number: isize) -> Option<Window> {
        self.0.windowWithWindowNumber(number).map(Window)
    }

    /// The window receiving keyboard input.
    pub fn key_window(&self) -> Option<Window> {
        self.0.keyWindow().map(Window)
    }

    /// The window the application treats as its main one.
    pub fn main_window(&self) -> Option<Window> {
        self.0.mainWindow().map(Window)
    }

    /// Update all windows.
    pub fn update_windows(&self) {
        self.0.updateWindows();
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

impl Event {
    /// The window number the event belongs to.
    pub fn window_number(&self) -> isize {
        self.0.windowNumber()
    }

    /// The event type number.
    pub fn type_number(&self) -> u64 {
        self.0.r#type().0 as u64
    }

    fn uptime() -> f64 {
        if AnyClass::get(c"NSProcessInfo").is_none() {
            return 0.0;
        }
        NSProcessInfo::processInfo().systemUptime()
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
}
