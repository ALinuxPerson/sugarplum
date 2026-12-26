//! Which app is in front and who gets the keys.

use sugarplum_models::{ConnectionId, KeyFocusId, KeyFocusOptions, Pid};

use crate::key_focus::KeyFocusStack;
use crate::{KeyFocusNotice, WindowKey};

/// The front app, and what gets the keys in its place: a connection that took them, before a window that was clicked.
///
/// It does not know which connections are open or which windows are on screen: that is up to the caller.
#[derive(Default)]
pub(crate) struct Focus {
    /// The front app: it has the menu bar and, unless [`Self::key_window`] or [`Self::taken`] says otherwise, the keyboard.
    active: Option<Pid>,
    /// The apps that have been in front, the latest first, until their last connection closes.
    recent: Vec<Pid>,
    /// A window whose app gets the keys although the app is not the front one, such as a
    /// nonactivating panel that was clicked. Cleared when another app comes to the front.
    key_window: Option<WindowKey>,
    /// The window of a left press whose click activation has not happened yet: it waits for the
    /// owner's deferred-ordering request or for the release.
    pending_click: Option<WindowKey>,
    /// The connections that took the keys.
    taken: KeyFocusStack,
}

impl Focus {
    /// The front app.
    pub const fn active(&self) -> Option<Pid> {
        self.active
    }

    /// Make an app the front one and forget the key window. Returns `None`, changing nothing, if it is in front already, and
    /// otherwise the front app before it, which is `Some(None)` if there was none.
    pub fn activate(&mut self, pid: Pid) -> Option<Option<Pid>> {
        if self.active == Some(pid) {
            return None;
        }
        self.key_window = None;
        self.recent.retain(|&other| other != pid);
        self.recent.insert(0, pid);
        Some(self.active.replace(pid))
    }

    /// The last connection of an app closed. Returns whether it was the front one, in which case there is none now. The key
    /// window stays: a panel at or above the Dock's level keeps the keys when no window is left that brings another app to the
    /// front.
    pub fn forget_process(&mut self, pid: Pid) -> bool {
        self.recent.retain(|&other| other != pid);
        self.active.take_if(|front| *front == pid).is_some()
    }

    /// The apps that have been in front and are not now, the latest first.
    pub fn behind_front(&self) -> impl Iterator<Item = Pid> {
        let behind = self.recent.iter().copied();
        behind.filter(|&pid| self.active != Some(pid))
    }

    /// The window whose app gets the keys although it is not the front one, on screen or not.
    pub const fn key_window(&self) -> Option<WindowKey> {
        self.key_window
    }

    /// A window was clicked. One that prevents activation becomes the key window, unless its app is in front and gets the keys
    /// anyway. In every other case there is no key window from now on, and the caller activates the app of a window that does
    /// not prevent it.
    pub fn click(&mut self, key: WindowKey, prevents_activation: bool) {
        let behind = self.active != Some(key.0);
        self.key_window = (prevents_activation && behind).then_some(key);
    }

    /// Wait to carry out the click on a window, or on none, in place of the one that was waited for.
    pub const fn wait_for_click(&mut self, key: Option<WindowKey>) {
        self.pending_click = key;
    }

    /// The window of the click that was waited for, which is no longer.
    pub const fn take_pending_click(&mut self) -> Option<WindowKey> {
        self.pending_click.take()
    }

    /// Wait no longer for the click on this window. Returns whether it was waited for: a click on another window stays.
    pub fn take_pending_click_on(&mut self, key: WindowKey) -> bool {
        self.pending_click.take_if(|held| *held == key).is_some()
    }

    /// Forget a window that left the screen or the server as the key window and the window of a pending click.
    pub fn forget_window(&mut self, key: WindowKey) {
        self.key_window.take_if(|held| *held == key);
        self.pending_click.take_if(|held| *held == key);
    }

    /// The connection that took the keys and has them now.
    pub fn taker(&self) -> Option<ConnectionId> {
        self.taken.head()
    }

    /// How often a connection took the keys without releasing them.
    pub fn taken_by(&self, client: ConnectionId) -> usize {
        self.taken.count(client)
    }

    /// Give a connection the keys ([`KeyFocusStack::take`]).
    pub fn take(
        &mut self,
        client: ConnectionId,
        options: KeyFocusOptions,
    ) -> (KeyFocusId, Vec<KeyFocusNotice>) {
        self.taken.take(client, options, self.active)
    }

    /// Release what one [`Self::take`] of a connection's own took. `None` if there is no such one.
    pub fn release(&mut self, client: ConnectionId, id: KeyFocusId) -> Option<Vec<KeyFocusNotice>> {
        self.taken.release(client, id, self.active)
    }

    /// Give the keys back to the front app, unless the connection that has them keeps them ([`KeyFocusStack::release_all`]).
    pub fn release_all(&mut self) -> Vec<KeyFocusNotice> {
        self.taken.release_all(self.active)
    }

    /// Release everything that a connection that closed took.
    pub fn forget_connection(&mut self, client: ConnectionId) -> Vec<KeyFocusNotice> {
        self.taken.forget_connection(client, self.active)
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::WindowId;

    use super::*;

    const FRONT: Pid = Pid(10);
    const OTHER: Pid = Pid(20);
    /// A window of the app that is not in front.
    const PANEL: WindowKey = (OTHER, WindowId(100));

    /// `FRONT` in front, and `PANEL` clicked without that changing it.
    fn with_key_window() -> Focus {
        let mut focus = Focus::default();
        assert_eq!(focus.activate(FRONT), Some(None));
        focus.click(PANEL, true);
        assert_eq!(focus.key_window(), Some(PANEL));
        focus
    }

    #[test]
    fn activating_the_front_app_changes_nothing() {
        let mut focus = with_key_window();
        assert_eq!(focus.activate(FRONT), None);
        assert_eq!(focus.active(), Some(FRONT));
        assert_eq!(focus.key_window(), Some(PANEL));
    }

    #[test]
    fn activating_another_app_forgets_the_key_window() {
        let mut focus = with_key_window();
        assert_eq!(focus.activate(OTHER), Some(Some(FRONT)));
        assert_eq!(focus.active(), Some(OTHER));
        assert_eq!(focus.key_window(), None);
    }

    #[test]
    fn the_key_window_stays_when_the_front_app_is_gone() {
        let mut focus = with_key_window();
        assert!(!focus.forget_process(OTHER));
        assert_eq!(focus.active(), Some(FRONT));
        assert!(focus.forget_process(FRONT));
        assert_eq!(focus.active(), None);
        assert_eq!(focus.key_window(), Some(PANEL));
    }

    #[test]
    fn the_apps_behind_the_front_one_are_those_that_were_in_front_the_latest_first() {
        let mut focus = Focus::default();
        let third = Pid(30);
        for pid in [FRONT, OTHER, third, FRONT] {
            let _ = focus.activate(pid);
        }
        let behind = |focus: &Focus| focus.behind_front().collect::<Vec<_>>();
        assert_eq!(behind(&focus), [third, OTHER]);
        // One that goes is forgotten, whether it is in front or not.
        let _ = focus.forget_process(third);
        assert_eq!(behind(&focus), [OTHER]);
        let _ = focus.forget_process(FRONT);
        assert_eq!(behind(&focus), [OTHER]);
        let _ = focus.activate(OTHER);
        assert_eq!(behind(&focus), []);
    }

    #[test]
    fn a_click_makes_only_a_window_behind_the_front_app_that_prevents_activation_the_key_window() {
        let own = (FRONT, WindowId(101));
        for (clicked, prevents, expected) in [
            (PANEL, true, Some(PANEL)),
            (own, true, None),
            (PANEL, false, None),
            // Its app is in front already, so activating that would not clear the key window.
            (own, false, None),
        ] {
            let mut focus = with_key_window();
            focus.click(clicked, prevents);
            assert_eq!(focus.key_window(), expected, "{clicked:?} {prevents}");
            assert_eq!(focus.active(), Some(FRONT));
        }
    }

    #[test]
    fn a_window_that_goes_is_neither_the_key_window_nor_waited_for() {
        let mut focus = with_key_window();
        focus.wait_for_click(Some(PANEL));
        // Neither the same number of another process nor another window of the same one is it.
        for other in [(FRONT, PANEL.1), (OTHER, WindowId(101))] {
            focus.forget_window(other);
            assert_eq!(focus.key_window(), Some(PANEL));
            assert_eq!(focus.pending_click, Some(PANEL));
        }
        focus.forget_window(PANEL);
        assert_eq!(focus.key_window(), None);
        assert_eq!(focus.take_pending_click(), None);
    }

    #[test]
    fn a_click_is_carried_out_once_and_only_for_its_own_window() {
        let mut focus = Focus::default();
        focus.wait_for_click(Some(PANEL));
        assert!(!focus.take_pending_click_on((OTHER, WindowId(101))));
        assert!(focus.take_pending_click_on(PANEL));
        assert!(!focus.take_pending_click_on(PANEL));
        assert_eq!(focus.take_pending_click(), None);
        focus.wait_for_click(Some(PANEL));
        assert_eq!(focus.take_pending_click(), Some(PANEL));
        assert!(!focus.take_pending_click_on(PANEL));
    }
}
