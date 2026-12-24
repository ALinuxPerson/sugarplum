//! The operations on the session's state that both protocols share: what a client's request does once it is decoded and
//! checked. The socket protocol's requests ([`crate::requests`]) and Apple's Mach requests both end here.
//!
//! [`WindowServer::apply`] hands a message to the method that carries it out. The methods are in the children, by subject.
//! Each returns whether the screen changed; `status` is whether the window was a status item when the message came.

mod appearance;
mod frames;
mod menu_bar;
mod ordering;
mod screen;
mod windows;

use sugarplum_models::{Pid, PixelSize, Seq};
use sugarplum_protocol::{ClientMessage, ServerMessage};

use crate::{Backings, ChangeKind, Effects, Window, WindowKey, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Change the state as an accepted message of process `pid` says. Returns whether the screen
    /// changed.
    ///
    /// This is where the requests of every protocol end. The caller has checked that the sender may make this one: `apply`
    /// itself does not look at who owns the window. `seq` numbers the answer of the requests that are answered later (a
    /// screenshot, a window list); no other request is answered here. Messages to clients and the
    /// [changes](Effects::changes) a layer may follow are added to `fx`.
    pub fn apply(
        &mut self,
        pid: Pid,
        seq: Seq,
        mut message: ClientMessage,
        fx: &mut Effects,
    ) -> bool {
        use ClientMessage as C;
        self.send_keyboard_layout(pid, fx);
        let key = (pid, message.wid());
        self.stack_new_window(key, &message);
        let status = self.stacking.status.contains(&key);
        self.keep_origin(key, status, &mut message);
        let slot_resized = status && self.changes_size(key, &message);
        let size_before = self.windows.get(key).map(Window::pixel_size);
        let changed = match message {
            C::StatusItem { registered, .. } => {
                self.register_status_item(key, registered, status, fx)
            }
            C::AppPolicy(policy) => self.set_app_policy(pid, policy),
            C::Create {
                rect, backing_type, ..
            } => self.place_new_window(key, rect, backing_type),
            C::Shape { rect, .. } => self.shape_window(key, rect),
            C::Move { origin, .. } => self.move_window(key, origin),
            C::Order {
                place, relative_to, ..
            } => {
                self.order_window(key, place, relative_to, fx);
                true
            }
            C::Title { title, .. } => self.title_window(key, title),
            C::Flush {
                size,
                stride,
                generation,
                frame,
                ..
            } => {
                let taken = self.flush_window(key, size, stride, generation, frame);
                // A refused frame changed nothing, so nothing follows it either.
                if !taken {
                    return false;
                }
                taken
            }
            C::Release { .. } => self.release_window(key, status, fx),
            C::Level { level, .. } => self.set_level(key, level, status),
            C::WindowFade { property, .. } => self.set_fade(key, property),
            C::WindowOpacity { opaque, .. } => self.set_opacity(key, opaque),
            C::WindowResolution { resolution, .. } => self.set_resolution(key, resolution),
            C::WindowTags { mask, clear, .. } => self.set_tags(key, mask, clear),
            C::AddToOrderingGroup {
                parent, ordering, ..
            } => self.add_to_ordering_group(key, parent, ordering),
            C::RemoveFromOrderingGroup { .. } => self.remove_from_ordering_group(key),
            C::DeferredOrdering { .. } => self.deferred_ordering(key, fx),
            C::ActivatePid { target, options } => self.request_activation(pid, target, options, fx),
            C::Screenshot { name, flags } => self.request_screenshot(pid, seq, name, flags, fx),
            C::WindowList { name } => self.request_window_list(pid, seq, name, fx),
            C::Connect
            | C::WindowBounds { .. }
            | C::WindowAt { .. }
            | C::WindowMetadata { .. }
            | C::Spaces { .. }
            | C::PointerState
            | C::BackgroundEvents { .. }
            | C::BackgroundMask { .. }
            | C::MenuBars(_)
            | C::Transaction { .. }
            | C::CopyOrderingGroup { .. }
            | C::MachRequest { .. }
            | C::MachMemoryData { .. }
            | C::MachFrontAppReported { .. }
            | C::Present
            | C::DockBounds => {
                tracing::debug!("unhandled request pid={pid}");
                false
            }
        };
        if slot_resized {
            self.layout_status(Some(key), fx);
        }
        self.report_new_size(key, size_before, fx);
        changed
    }

    /// Send a process the keyboard layout with its first message.
    fn send_keyboard_layout(&mut self, pid: Pid, fx: &mut Effects) {
        if self.sessions.needs_layout(pid) {
            let name = self.config.keyboard_layout.clone();
            tracing::info!(pid = pid.0, layout = %name, "sending keyboard layout");
            self.notify(pid, ServerMessage::KeyboardLayout { name }, fx);
        }
    }

    /// Put a window the server does not have yet in the stack, if `message` is one that places a window.
    fn stack_new_window(&mut self, key: WindowKey, message: &ClientMessage) {
        use ClientMessage as C;
        let places = matches!(
            message,
            C::Create { .. }
                | C::Shape { .. }
                | C::Move { .. }
                | C::Order { .. }
                | C::Title { .. }
                | C::Flush { .. }
        );
        if places && !self.windows.contains(key) {
            self.stacking.push(key, &self.windows);
        }
    }

    /// Put the window's current origin in `message` where it may not move the window: status slots and shapes in window
    /// coordinates keep it.
    fn keep_origin(&self, key: WindowKey, status: bool, message: &mut ClientMessage) {
        use ClientMessage as C;
        if let Some(win) = self.windows.get(key) {
            match message {
                C::Create { rect, .. } if status => rect.origin = win.rect.origin,
                C::Shape {
                    rect, keep_origin, ..
                } if status || *keep_origin => rect.origin = win.rect.origin,
                C::Move { origin, .. } if status => *origin = win.rect.origin,
                _ => {}
            }
        }
    }

    /// Whether `message` gives the window another size than it has.
    fn changes_size(&self, key: WindowKey, message: &ClientMessage) -> bool {
        use ClientMessage as C;
        match message {
            C::Create { rect, .. } | C::Shape { rect, .. } => self
                .windows
                .get(key)
                .is_some_and(|win| win.rect.size != rect.size),
            _ => false,
        }
    }

    /// Report a window whose size in pixels is no longer the one it had `before`. One that was just made or released has none
    /// to compare.
    fn report_new_size(&self, key: WindowKey, before: Option<PixelSize>, fx: &mut Effects) {
        if let Some(before) = before
            && let Some(size) = self.windows.get(key).map(Window::pixel_size)
            && size != before
        {
            fx.report(ChangeKind::WindowResized { key, size });
        }
    }
}
