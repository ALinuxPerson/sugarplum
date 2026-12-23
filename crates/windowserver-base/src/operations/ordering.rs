//! Which window is in front, and which app has the keyboard as a result.

use sugarplum_models::{FrontOptions, GroupOrdering, OrderPlace, Pid, WindowId};

use crate::{Backings, Effects, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Make `target` the front app, as `requester` asked: `ActivatePid` from a socket client and
    /// `SetFrontProcess` from a Mach client both end here. Returns whether the screen changed.
    pub(crate) fn request_activation(
        &mut self,
        pid: Pid,
        target: Pid,
        options: FrontOptions,
        fx: &mut Effects,
    ) -> bool {
        if target == Pid::default() {
            return false;
        }
        if self.sessions.client_for(target).is_none() {
            tracing::info!(
                requester = pid.0,
                target = target.0,
                options = options.bits(),
                "activation request dropped: target not connected"
            );
            return false;
        }
        // Big Sur leaves raising to the app's own `SLSOrderFrontConditionally`, except
        // perhaps with the all-windows option.
        let raised = if options.contains(FrontOptions::ALL_WINDOWS) {
            let windows = &self.windows;
            self.stacking.raise_each_in_level(windows, |k| {
                k.0 == target
                    && windows
                        .get(k)
                        .is_some_and(|win| win.mapped && win.is_focusable())
            })
        } else {
            0
        };
        let activated = self.activate(target, fx);
        tracing::info!(
            requester = pid.0,
            target = target.0,
            options = options.bits(),
            windows = raised,
            activated,
            "activation requested"
        );
        raised > 0 || activated
    }

    pub(crate) fn order_window(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Effects,
    ) {
        let front = place == OrderPlace::Out && self.is_active_front(key);
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        // An order-out with the fade property set keeps the window drawn, fading, though it is
        // ordered out in every other way; a second order-out or an order-in ends the fade at once.
        let was_fading = win.is_fading();
        let fades = place == OrderPlace::Out && !was_fading && win.start_fade();
        if !fades {
            win.end_fade();
        }
        win.mapped = place != OrderPlace::Out;
        win.ordered = Some(win.mapped);
        if fades {
            tracing::debug!(
                pid = key.0.0,
                wid = key.1.0,
                duration_ms = win.fade_duration.as_millis() as u64,
                "fade started"
            );
        } else if was_fading {
            tracing::debug!(pid = key.0.0, wid = key.1.0, "fade cut short");
        }
        self.stacking.place(key, place, relative_to, &self.windows);
        let (pid, wid) = key;
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            place = i32::from(place),
            "window ordered"
        );
        if place == OrderPlace::Out {
            self.forget_input_focus(key);
        }
        self.pass_focus_on(front, fx);
    }

    /// Order a window with the windows attached under it. Out orders them all out. Any other place
    /// puts the window where a single order would, then each attached window that is ordered in
    /// directly above or below its parent, keeping group order; one that is ordered out stays out.
    pub(crate) fn order_group(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Effects,
    ) {
        self.order_window(key, place, relative_to, fx);
        if place == OrderPlace::Out {
            for member in self.groups.descendants(key) {
                self.order_window(member, OrderPlace::Out, WindowId::NONE, fx);
            }
        } else {
            self.place_attached(key, fx);
        }
    }

    /// Put the windows attached under `parent` against it, and theirs against them.
    fn place_attached(&mut self, parent: WindowKey, fx: &mut Effects) {
        let (mut above, mut below) = (parent, parent);
        for (child, ordering) in self.groups.children(parent).to_vec() {
            if !self.windows.get(child).is_some_and(|win| win.mapped) {
                continue;
            }
            let (place, anchor) = match ordering {
                GroupOrdering::Above => (OrderPlace::Above, above),
                GroupOrdering::Below => (OrderPlace::Below, below),
            };
            self.order_window(child, place, anchor.1, fx);
            self.place_attached(child, fx);
            // The next sibling goes beyond everything that was just placed with this one.
            let mut placed = vec![child];
            placed.extend(self.groups.descendants(child));
            placed.retain(|&member| self.windows.get(member).is_some_and(|win| win.mapped));
            match ordering {
                GroupOrdering::Above => above = self.stacking.highest(&placed).unwrap_or(child),
                GroupOrdering::Below => below = self.stacking.lowest(&placed).unwrap_or(child),
            }
        }
    }

    /// Whether `key` is the front window of the active app, the one that receives the next key.
    pub(super) fn is_active_front(&self, key: WindowKey) -> bool {
        self.sessions.active == Some(key.0) && self.front_window() == Some(key)
    }

    /// After the active app's front window (see [`Self::is_active_front`]) left the screen, by being
    /// ordered out or released: activate the owner of the window that now receives the next key.
    /// AppKit can close its last document without disconnecting. Whichever of the order-out and the
    /// release comes first does it, and the other finds the window no longer front.
    pub(super) fn pass_focus_on(&mut self, was_front: bool, fx: &mut Effects) {
        if was_front && let Some((next, _)) = self.front_window() {
            self.activate(next, fx);
        }
    }

    /// Forget a window that left the screen or the server as the key-focus window or the
    /// window of a pending click.
    pub(super) fn forget_input_focus(&mut self, key: WindowKey) {
        if self.sessions.key_focus == Some(key) {
            self.sessions.key_focus = None;
        }
        if self.sessions.pending_click == Some(key) {
            self.sessions.pending_click = None;
        }
    }
}
