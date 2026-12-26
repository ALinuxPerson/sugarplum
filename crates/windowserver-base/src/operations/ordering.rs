//! Which window is in front, by its level, its place in the stack and its ordering group, and which app has the keyboard as a
//! result.

use std::cmp::Ordering;

use sugarplum_models::{FrontOptions, GroupOrdering, OrderPlace, Pid, WindowId, WindowLevel};

use crate::{Backings, Event, Outgoing, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Make `target` the front app, as the process `pid` asked. Nothing happens if it is not connected.
    pub(crate) fn request_activation(
        &mut self,
        pid: Pid,
        target: Pid,
        options: FrontOptions,
        fx: &mut Outgoing,
    ) {
        if target == Pid::default() {
            return;
        }
        if self.connections.client_for(target).is_none() {
            tracing::info!(
                requester = pid.0,
                target = target.0,
                options = options.bits(),
                "activation request dropped: target not connected"
            );
            return;
        }
        // Big Sur leaves raising to the app's own `SLSOrderFrontConditionally`, except
        // perhaps with the all-windows option.
        let raised = if options.contains(FrontOptions::ALL_WINDOWS) {
            let windows = &self.windows;
            self.stacking.raise_each_in_level(windows, |k| {
                k.0 == target
                    && windows
                        .get(k)
                        .is_some_and(|win| win.ordered && win.is_focusable())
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
        fx.redraw |= raised > 0 || activated;
    }

    /// Carry out the click activation that waits for the window's owner, if there is one.
    pub(crate) fn complete_pending_click(&mut self, key: WindowKey, fx: &mut Outgoing) {
        let (pid, wid) = key;
        if self.connections.pending_click == Some(key) {
            self.connections.pending_click = None;
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering completes the click"
            );
            fx.redraw |= self.complete_click(key, fx);
        } else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "deferred ordering without a pending click"
            );
        }
    }

    /// Order a window alone: in, at a place among the others of its level, or out. Ordering the front app's front window out
    /// makes the owner of the next one the front app.
    pub(crate) fn order_window(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Outgoing,
    ) {
        let front = place == OrderPlace::Out && self.is_active_front(key);
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        fx.redraw = true;
        // An order-out with the fade property set keeps the window drawn, fading, though it is
        // ordered out in every other way; a second order-out or an order-in ends the fade at once.
        // A fade to another opacity goes on while the window stays on screen.
        let was_fading = win.is_fading();
        let fades = place == OrderPlace::Out && !was_fading && win.start_fade();
        if !fades && (was_fading || place == OrderPlace::Out) {
            win.end_fade();
        }
        win.ordered = place != OrderPlace::Out;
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
    /// directly above or below its parent, keeping group order; one that is ordered out stays out. An
    /// attached window of another level stays in it, at the end nearest to its parent.
    pub(crate) fn order_group(
        &mut self,
        key: WindowKey,
        place: OrderPlace,
        relative_to: WindowId,
        fx: &mut Outgoing,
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
    fn place_attached(&mut self, parent: WindowKey, fx: &mut Outgoing) {
        // The parent and what was placed on each side of it so far.
        let (mut above, mut below) = (vec![parent], vec![parent]);
        for (child, ordering) in self.groups.children(parent).to_vec() {
            let Some(child_win) = self.windows.get(child).filter(|win| win.ordered) else {
                continue;
            };
            let level = child_win.level;
            // The child goes beyond what was placed on its side, but not beyond a window whose level is
            // further out than its own: that would send it to the end of its level, away from the parent.
            let reachable = |placed: &[WindowKey], further: Ordering| -> Vec<WindowKey> {
                let within = |key: &WindowKey| {
                    self.windows
                        .get(*key)
                        .is_some_and(|win| win.ordered && win.level.cmp(&level) != further)
                };
                placed.iter().copied().filter(within).collect()
            };
            let (place, anchor, side) = match ordering {
                GroupOrdering::Above => (
                    OrderPlace::Above,
                    self.stacking.highest(&reachable(&above, Ordering::Greater)),
                    &mut above,
                ),
                GroupOrdering::Below => (
                    OrderPlace::Below,
                    self.stacking.lowest(&reachable(&below, Ordering::Less)),
                    &mut below,
                ),
            };
            side.push(child);
            side.extend(self.groups.descendants(child));
            self.order_window(child, place, anchor.unwrap_or(parent).1, fx);
            self.place_attached(child, fx);
        }
    }

    /// Set a window's own level, which is not the one it is stacked at if it has a [system level](Self::set_system_level). A
    /// status item keeps its level.
    pub(crate) fn set_window_level(
        &mut self,
        key: WindowKey,
        level: WindowLevel,
        fx: &mut Outgoing,
    ) {
        let (pid, wid) = key;
        if !self.windows.contains(key) {
            return;
        }
        fx.redraw = true;
        let level = if self.status_items.contains(key) {
            WindowLevel::Status
        } else {
            level
        };
        // A system level stays in place of the new one.
        match self.windows.get_mut(key).map(|win| &mut win.own_level) {
            Some(Some(own)) => *own = level,
            _ => self.change_level(key, level),
        }
        tracing::info!(
            pid = pid.0,
            wid = wid.0,
            level = i32::from(level),
            "window level set"
        );
    }

    /// Give a window a system level, which counts instead of its own level from now on.
    /// [`Window::own_level`](crate::Window::own_level) stays what it was.
    pub(crate) fn set_system_level(
        &mut self,
        key: WindowKey,
        level: WindowLevel,
        fx: &mut Outgoing,
    ) {
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        fx.redraw = true;
        win.own_level.get_or_insert(win.level);
        self.change_level(key, level);
        tracing::info!(
            pid = key.0.0,
            wid = key.1.0,
            level = i32::from(level),
            "window system level set"
        );
    }

    /// Give a window a level. Every change of a level ends here, because the stack is sorted by level.
    /// As on Big Sur, the level it already has moves nothing, and a new one takes the window to its top.
    /// If windows of its ordering group that are ordered in and at the new level belong above it, all of
    /// the group's windows there go to the top together, in group order. Those at other levels stay where
    /// they are, and so do activation and the keyboard.
    pub(crate) fn change_level(&mut self, key: WindowKey, level: WindowLevel) {
        let Some(win) = self.windows.get_mut(key).filter(|win| win.level != level) else {
            return;
        };
        win.level = level;
        let ordered = win.ordered;
        self.stacking.level_changed(key, &self.windows);
        if !ordered {
            return;
        }
        let mut group = self.groups.bottom_to_top(key);
        group.retain(|&member| {
            self.windows
                .get(member)
                .is_some_and(|win| win.ordered && win.level == level)
        });
        if group.last() != Some(&key) {
            for member in group {
                self.stacking.raise_in_level(member, &self.windows);
            }
        }
    }

    /// Attach a window to another of the same process and connection, instead of the one it is attached to. Nothing changes if
    /// there is no such window, or if it is attached to this one itself.
    pub(crate) fn add_to_ordering_group(
        &mut self,
        key: WindowKey,
        parent: WindowId,
        ordering: GroupOrdering,
    ) {
        let (pid, wid) = key;
        let parent_key = (pid, parent);
        let same_owner = self.windows.get(parent_key).map(|win| win.owner)
            == self.windows.get(key).map(|win| win.owner);
        let attached = same_owner && self.groups.attach(parent_key, key, ordering);
        tracing::debug!(
            pid = pid.0,
            parent = parent.0,
            child = wid.0,
            ordering = i32::from(ordering),
            attached,
            "ordering group add"
        );
    }

    /// Detach a window from the one it is attached to. Those attached to it stay with it.
    pub(crate) fn remove_from_ordering_group(&mut self, key: WindowKey) {
        let (pid, wid) = key;
        self.groups.detach_from_parent(key);
        tracing::debug!(pid = pid.0, wid = wid.0, "ordering group remove");
    }

    /// Detach a window from the one it is attached to, and those attached to it from it.
    pub(crate) fn leave_ordering_group(&mut self, key: WindowKey) {
        self.groups.detach_all(key);
    }

    /// Whether `key` is the front window of the active app, the one that receives the next key.
    pub(crate) fn is_active_front(&self, key: WindowKey) -> bool {
        self.connections.active == Some(key.0) && self.front_window() == Some(key)
    }

    /// Give an app the menu bar and keyboard. `false` if it already had them.
    pub(crate) fn activate(&mut self, pid: Pid, fx: &mut Outgoing) -> bool {
        if self.connections.active == Some(pid) {
            return false;
        }
        let previous = self.connections.active.replace(pid);
        self.connections.key_focus = None;
        tracing::info!(pid = pid.0, ?previous, "app activated");
        self.key_focus_front_changed(fx);
        // The bar follows the front app.
        if let Some(client) = self.connections.client_for(pid)
            && self.menu_bars.set_owner(client)
        {
            tracing::debug!(pid = pid.0, cid = client.0, "menu bar owner");
            // The owner's record decides how much of the bar the status items get.
            self.layout_status(None, fx);
        }
        let told = previous.map(|previous| (previous, false));
        for (pid, active) in told.into_iter().chain([(pid, true)]) {
            if let Some(to) = self.connections.client_for(pid) {
                fx.events.push(Event::AppActivation { to, pid, active });
            }
        }
        true
    }

    /// After the active app's front window (see [`Self::is_active_front`]) left the screen, by being
    /// ordered out or released: activate the owner of the window that now receives the next key.
    /// AppKit can close its last document without disconnecting. Whichever of the order-out and the
    /// release comes first does it, and the other finds the window no longer front.
    pub(crate) fn pass_focus_on(&mut self, was_front: bool, fx: &mut Outgoing) {
        if was_front && let Some((next, _)) = self.front_window() {
            self.activate(next, fx);
        }
    }

    /// Forget a window that left the screen or the server as the key-focus window or the
    /// window of a pending click.
    pub(crate) fn forget_input_focus(&mut self, key: WindowKey) {
        if self.connections.key_focus == Some(key) {
            self.connections.key_focus = None;
        }
        if self.connections.pending_click == Some(key) {
            self.connections.pending_click = None;
        }
    }
}
