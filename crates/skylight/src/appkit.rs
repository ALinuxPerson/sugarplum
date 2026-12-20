//! AppKit scheduling, activation and menus.

use crate::{SkyLight, runtime};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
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

/// How many menus are being tracked. Menu tracking redraws on every pointer
/// move, whether or not a button is down.
static MENUS_TRACKING: AtomicUsize = AtomicUsize::new(0);

/// The newest menu bar press. A press whose menu has not opened by the time a newer one arrives
/// is dropped, so rapid clicking ends on the last title instead of opening every menu in turn.
static MENU_CLICKS: AtomicU64 = AtomicU64::new(0);

/// Count a menu bar press and return its number.
pub(crate) fn next_menu_click() -> u64 {
    MENU_CLICKS.fetch_add(1, Ordering::AcqRel) + 1
}

/// What the menu bar press being handled should do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PressAction {
    /// No menu is open, so open the title's menu.
    Open,
    /// A menu is open. Close it and open the clicked title's.
    Switch,
    /// The clicked title's own menu is open. Close it.
    Close,
}

/// Which menu bar press is waiting for its release: 0 none, 1 one that opens a menu, 2 one that
/// also sent a press to the open menu's tracking loop, which then needs a release of its own.
static MENU_PRESSED: AtomicU8 = AtomicU8::new(0);

pub(crate) fn note_menu_press(synthetic: bool) {
    MENU_PRESSED.store(1 + u8::from(synthetic), Ordering::Release);
}

/// Whether a handled menu bar press is waiting for its release, and if so whether it sent the
/// open menu a press of its own. Clears that.
pub(crate) fn take_menu_press() -> Option<bool> {
    match MENU_PRESSED.swap(0, Ordering::AcqRel) {
        0 => None,
        state => Some(state == 2),
    }
}

/// The menu bar's titles as `(left, right)` in screen points, and which one's menu is open. Read
/// from the socket thread, which cannot ask HIToolbox, so `track_menu` fills it in on the main one.
#[derive(Default)]
struct Titles {
    spans: Vec<(i16, i16)>,
    open: Option<(i16, i16)>,
    /// The title a pointer move already asked to switch to, until that menu opens.
    switching: Option<(i16, i16)>,
}

impl Titles {
    fn at(&self, x: f64) -> Option<(i16, i16)> {
        self.spans
            .iter()
            .copied()
            .find(|&(left, right)| (f64::from(left)..f64::from(right)).contains(&x))
    }
}

impl Titles {
    /// What a press at `x` does while a menu is open.
    fn press(&mut self, x: f64) -> PressAction {
        let action = match (self.at(x), self.open) {
            (Some(title), Some(open)) if title == open => PressAction::Close,
            _ => PressAction::Switch,
        };
        // The press carries out any switch the pointer was waiting to make.
        self.switching = None;
        action
    }

    /// The title a pointer at `x` should switch to, if it has not asked yet. A pointer back over
    /// the open title, or off every title, withdraws a request still waiting.
    fn hover(&mut self, x: f64) -> Option<(i16, i16)> {
        let Some(title) = self.at(x) else {
            self.switching = None;
            return None;
        };
        if self.open == Some(title) {
            self.switching = None;
            return None;
        }
        if self.switching == Some(title) {
            return None;
        }
        self.switching = Some(title);
        Some(title)
    }

    /// Take over the switch to `title` if it is still wanted. `false` if a press or another
    /// switch replaced it.
    fn claim(&mut self, title: (i16, i16)) -> bool {
        self.switching.take() == Some(title)
    }

    /// A menu window now stands at `x`: its title is the open one. The menu bar's own tracking
    /// loop switches menus without us, so this is how the open title is known.
    fn shown(&mut self, x: f64) {
        let nearest = self
            .spans
            .iter()
            .copied()
            .map(|span| (span, (f64::from(span.0) - x).abs()))
            .filter(|&(_, distance)| distance <= MENU_ALIGNMENT)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((title, _)) = nearest {
            self.open = Some(title);
            if self.switching == Some(title) {
                self.switching = None;
            }
        }
    }
}

/// How far a menu window's left edge may lie from its title's, in points.
const MENU_ALIGNMENT: f64 = 12.0;

static TITLES: Mutex<Titles> = Mutex::new(Titles {
    spans: Vec::new(),
    open: None,
    switching: None,
});

/// What a menu bar press at `x` does.
pub(crate) fn menubar_press(x: f64) -> PressAction {
    if !menu_tracking() {
        return PressAction::Open;
    }
    crate::lock(&TITLES).press(x)
}

/// The title whose menu a pointer at `x` in the menu bar should switch to, as dragging across the
/// bar does on a Mac, or `None` if it is over the open menu's title, no title, or one already
/// asked for. Asks once per title. A press that follows takes the request over, see
/// [`menubar_press`].
pub(crate) fn menubar_hover_switches(x: f64) -> Option<(i16, i16)> {
    if !menu_tracking() {
        return None;
    }
    crate::lock(&TITLES).hover(x)
}

/// Take over a switch asked for by [`menubar_hover_switches`] if no press, other switch or menu
/// opening has replaced it since. Returns its click number, taken under the same lock so a press
/// that arrives later is numbered after it and wins.
pub(crate) fn claim_switch(title: (i16, i16)) -> Option<u64> {
    let mut titles = crate::lock(&TITLES);
    titles.claim(title).then(next_menu_click)
}

/// A menu window was ordered in at screen x `x` while a menu is open.
pub(crate) fn menu_window_shown(x: f64) {
    if menu_tracking() {
        crate::lock(&TITLES).shown(x);
    }
}

/// How long a close click counts as still closing the menu.
const DISMISS_WINDOW: Duration = Duration::from_secs(1);

/// Whether the open menu has already been sent the click that closes it. One is enough: closing
/// takes a moment, and every further click sent meanwhile is one more event for the app to work
/// through before it can open the next menu. A claim whose menu never closes expires.
#[derive(Default)]
struct Dismissal(Option<Instant>);

impl Dismissal {
    fn begin(&mut self, now: Instant) -> bool {
        if self
            .0
            .is_some_and(|at| now.saturating_duration_since(at) < DISMISS_WINDOW)
        {
            return false;
        }
        self.0 = Some(now);
        true
    }
}

static DISMISSING: Mutex<Dismissal> = Mutex::new(Dismissal(None));

/// Claim the right to close the open menu. `false` if a click for that was already sent.
pub(crate) fn begin_dismiss() -> bool {
    crate::lock(&DISMISSING).begin(Instant::now())
}

/// Give the claim back, because its click was not sent.
pub(crate) fn cancel_dismiss() {
    crate::lock(&DISMISSING).0 = None;
}

/// Counts a menu as open for as long as it lives, even if tracking unwinds.
struct Tracking;

impl Tracking {
    fn begin() -> Self {
        // A claim made just as the last menu closed must not carry over to this one.
        cancel_dismiss();
        MENUS_TRACKING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for Tracking {
    fn drop(&mut self) {
        MENUS_TRACKING.fetch_sub(1, Ordering::AcqRel);
        cancel_dismiss();
    }
}

/// Whether a menu is open in this process.
pub(crate) fn menu_tracking() -> bool {
    MENUS_TRACKING.load(Ordering::Acquire) > 0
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
        let choice = {
            let _tracking = Tracking::begin();
            menu.pop_up(at)
        };
        MENU_TITLE.set(previous);
        tracing::debug!(choice, "menu selection");
        self.schedule_repaint();
    }

    pub(crate) fn track_menu(
        &'static self,
        point: Point,
        received: std::time::Instant,
        click: u64,
    ) {
        // Called on the main run loop.
        let queued_us = received.elapsed().as_micros() as u64;
        if click != MENU_CLICKS.load(Ordering::Acquire) {
            tracing::debug!(click, queued_us, "menu click superseded by a newer one");
            return;
        }
        // Whatever happens below, this request is no longer waiting.
        crate::lock(&TITLES).switching = None;
        let Some(app) = Application::shared().filter(|app| app.is_active()) else {
            return;
        };
        let Some(bar) = app.main_menu() else {
            return;
        };
        let menus: Vec<_> = bar
            .submenus()
            .into_iter()
            .filter_map(|menu| Some((menu.title_bounds()?, menu)))
            .collect();
        {
            let mut titles = crate::lock(&TITLES);
            titles.spans = menus
                .iter()
                .map(|&([_, left, _, right], _)| (left, right))
                .collect();
        }
        for ([top, left, bottom, right], menu) in menus {
            if (left..right).contains(&(point.x as i16))
                && (top..bottom).contains(&(point.y as i16))
            {
                // NSMenu takes a bottom-left screen point with a nil view.
                let at = Point {
                    x: left.into(),
                    y: f64::from(self.display_config().height) - f64::from(bottom),
                };
                tracing::info!(
                    queued_us,
                    scan_us = received.elapsed().as_micros() as u64 - queued_us,
                    "opening menu from the menu bar"
                );
                crate::lock(&TITLES).shown(f64::from(left));
                self.popup(&menu, at);
                crate::lock(&TITLES).open = None;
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
        if menu_tracking() {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn titles() -> Titles {
        Titles {
            spans: vec![(0, 40), (40, 90), (90, 150)],
            open: Some((0, 40)),
            switching: None,
        }
    }

    #[test]
    fn press_on_open_title_closes_and_elsewhere_switches() {
        let mut titles = titles();
        assert_eq!(titles.press(10.0), PressAction::Close);
        assert_eq!(titles.press(50.0), PressAction::Switch);
    }

    #[test]
    fn hover_asks_once_and_a_press_takes_it_over() {
        let mut titles = titles();
        assert_eq!(titles.hover(50.0), Some((40, 90)));
        assert_eq!(titles.hover(55.0), None);
        titles.press(55.0);
        assert!(!titles.claim((40, 90)));
    }

    #[test]
    fn hover_back_over_open_title_or_off_the_titles_withdraws() {
        let mut titles = titles();
        titles.hover(50.0);
        assert_eq!(titles.hover(10.0), None);
        assert!(!titles.claim((40, 90)));
        titles.hover(50.0);
        assert_eq!(titles.hover(500.0), None);
        assert!(!titles.claim((40, 90)));
    }

    #[test]
    fn claim_succeeds_once() {
        let mut titles = titles();
        titles.hover(50.0);
        assert!(titles.claim((40, 90)));
        assert!(!titles.claim((40, 90)));
    }

    #[test]
    fn shown_menu_follows_the_menu_the_app_switched_to() {
        let mut titles = titles();
        titles.hover(95.0);
        titles.shown(91.0);
        assert_eq!(titles.open, Some((90, 150)));
        assert_eq!(titles.switching, None);
        // Back at the original title, a hover over it now switches.
        assert_eq!(titles.hover(10.0), Some((0, 40)));
        // A window far from any title (a submenu) changes nothing.
        titles.shown(300.0);
        assert_eq!(titles.open, Some((90, 150)));
    }

    #[test]
    fn dismissal_claim_expires() {
        let mut dismissal = Dismissal::default();
        let start = Instant::now();
        assert!(dismissal.begin(start));
        assert!(!dismissal.begin(start + Duration::from_millis(500)));
        assert!(dismissal.begin(start + DISMISS_WINDOW));
    }
}
