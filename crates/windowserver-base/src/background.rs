//! Background event masks and shapes: events an app asked for while the
//! pointer is over a region, wherever the windows are.

use std::collections::BTreeMap;

use sugarplum_models::{ConnectionId, DesktopPoint, DesktopRect, MouseButton, Pid, WindowLevel};
use sugarplum_protocol::{InputAction, ServerMessage};

use crate::stacking::Stacking;
use crate::window::Windows;
use crate::{Backings, Effects, Window, WindowKey, WindowServer};

/// `CGEventType` numbers a mask has a bit for.
const LEFT_MOUSE_DOWN: u32 = 1;
const RIGHT_MOUSE_DOWN: u32 = 3;
const MOUSE_MOVED: u32 = 5;
const LEFT_MOUSE_DRAGGED: u32 = 6;
const RIGHT_MOUSE_DRAGGED: u32 = 7;
const MOUSE_ENTERED: u32 = 8;
const MOUSE_EXITED: u32 = 9;
const OTHER_MOUSE_DOWN: u32 = 25;
const OTHER_MOUSE_DRAGGED: u32 = 27;

/// Where the pointer must be for an app to get its background events.
#[derive(Debug)]
enum Region {
    /// Anywhere on the screen: a mask set without a shape.
    Screen,
    /// Inside any of these rectangles, such as the Dock's.
    Rects(Vec<DesktopRect>),
}

/// What one app set with `SLSSetBackgroundEventMaskAndShape`.
#[derive(Debug)]
struct Shape {
    mask: u32,
    region: Region,
    /// Whether the pointer was over the region the last time it was looked at.
    inside: bool,
}

impl Shape {
    fn contains(&self, point: DesktopPoint) -> bool {
        match &self.region {
            Region::Screen => true,
            Region::Rects(rects) => rects.iter().any(|rect| {
                let dx = i64::from(point.x) - i64::from(rect.origin.x);
                let dy = i64::from(point.y) - i64::from(rect.origin.y);
                (0..i64::from(rect.size.width)).contains(&dx)
                    && (0..i64::from(rect.size.height)).contains(&dy)
            }),
        }
    }

    const fn wants(&self, event_type: u32) -> bool {
        event_type < u32::BITS && self.mask & (1 << event_type) != 0
    }
}

/// Every app's background event shapes, by connection and `cid`.
#[derive(Debug, Default)]
pub(crate) struct Background {
    shapes: BTreeMap<(ConnectionId, u32), Shape>,
    /// Which apps were sent each button's press and for which window, so its release reaches them
    /// wherever the pointer has gone.
    pressed: Vec<(MouseButton, ConnectionId, Option<WindowKey>)>,
}

impl Background {
    pub fn remove_client(&mut self, client: ConnectionId) {
        self.shapes.retain(|&(owner, _), _| owner != client);
        self.pressed.retain(|&(_, owner, _)| owner != client);
    }
}

/// The topmost window of `client` at the pop-up menu level that is on screen: its open menu.
fn open_menu_window(
    stacking: &Stacking,
    windows: &Windows,
    active: Option<Pid>,
    client: ConnectionId,
) -> Option<WindowKey> {
    stacking
        .visible(windows, active)
        .rev()
        .find(|win| win.owner == client && win.level == WindowLevel::PopUpMenu)
        .map(Window::key)
}

/// The `CGEventType` an action is, if background events can carry it.
fn event_type(action: InputAction, pressed: Option<MouseButton>) -> Option<u32> {
    Some(match action {
        InputAction::Entered => MOUSE_ENTERED,
        InputAction::Exited => MOUSE_EXITED,
        InputAction::Motion => match pressed {
            None => MOUSE_MOVED,
            Some(MouseButton::Left) => LEFT_MOUSE_DRAGGED,
            Some(MouseButton::Right) => RIGHT_MOUSE_DRAGGED,
            Some(_) => OTHER_MOUSE_DRAGGED,
        },
        InputAction::Button { button, down } => {
            let base = match button {
                MouseButton::Left => LEFT_MOUSE_DOWN,
                MouseButton::Right => RIGHT_MOUSE_DOWN,
                _ => OTHER_MOUSE_DOWN,
            };
            base + u32::from(!down)
        }
        InputAction::Key { .. } => return None,
    })
}

impl<B: Backings> WindowServer<B> {
    /// The mask `client` last set for `cid`, or 0.
    pub(crate) fn background_mask(&self, client: ConnectionId, cid: u32) -> u32 {
        self.background
            .shapes
            .get(&(client, cid))
            .map_or(0, |shape| shape.mask)
    }

    /// Set, replace or (with a zero `mask`) clear an app's background events.
    /// With no `rects`, the region already set stays, and an app with none gets the whole screen.
    ///
    /// A shape set under the pointer sends [`InputAction::Entered`] at once, as
    /// if the pointer had just arrived, if the mask asks for it.
    pub(crate) fn set_background(
        &mut self,
        client: ConnectionId,
        cid: u32,
        mask: u32,
        rects: Option<Vec<DesktopRect>>,
        fx: &mut Effects,
    ) {
        tracing::debug!(
            client = client.0,
            cid,
            mask,
            rects = rects.as_ref().map(Vec::len),
            "background events"
        );
        if mask == 0 {
            self.background.shapes.remove(&(client, cid));
            return;
        }
        let old = self.background.shapes.remove(&(client, cid));
        let was = old.as_ref().is_some_and(|shape| shape.inside);
        let mut shape = Shape {
            mask,
            region: match (rects, old) {
                (Some(rects), _) => Region::Rects(rects),
                (None, Some(old)) => old.region,
                (None, None) => Region::Screen,
            },
            inside: false,
        };
        shape.inside = shape.contains(self.pointer.position);
        let action = if shape.inside {
            InputAction::Entered
        } else {
            InputAction::Exited
        };
        let transition = (shape.inside != was).then_some(action);
        let wanted = transition
            .is_some_and(|action| event_type(action, None).is_some_and(|event| shape.wants(event)));
        self.background.shapes.insert((client, cid), shape);
        if let (true, Some(action)) = (wanted, transition) {
            let under = self.window_at(self.pointer.position);
            self.send_background(client, action, under, fx);
        }
    }

    /// After the pointer moved: crossings of every shape, and moves the shapes
    /// want that the window under the pointer does not deliver itself.
    ///
    /// Moves for an app that set no shape go to its open menu window, if it has one. Others are
    /// for the window under the pointer.
    pub(crate) fn background_motion(
        &mut self,
        position: DesktopPoint,
        target: Option<WindowKey>,
        fx: &mut Effects,
    ) {
        let owner = self.owner_of(target);
        let pressed = self.pointer.snapshot(None).first_pressed();
        let mut events: Vec<(ConnectionId, InputAction, Option<WindowKey>)> = Vec::new();
        for (&(client, _), shape) in &mut self.background.shapes {
            let inside = shape.contains(position);
            if inside != shape.inside {
                shape.inside = inside;
                let action = if inside {
                    InputAction::Entered
                } else {
                    InputAction::Exited
                };
                if event_type(action, None).is_some_and(|event| shape.wants(event)) {
                    events.push((client, action, target));
                }
            }
            if inside
                && owner != Some(client)
                && event_type(InputAction::Motion, pressed).is_some_and(|event| shape.wants(event))
                && !events
                    .iter()
                    .any(|&(other, action, _)| other == client && action == InputAction::Motion)
            {
                let menu = match shape.region {
                    Region::Screen => open_menu_window(
                        &self.stacking,
                        &self.windows,
                        self.sessions.active,
                        client,
                    ),
                    Region::Rects(_) => None,
                };
                events.push((client, InputAction::Motion, menu.or(target)));
            }
        }
        for (client, action, tag) in events {
            self.send_background(client, action, tag, fx);
        }
    }

    /// Where a pointer move with no button down goes instead of `target`: while the app that owns
    /// `target` has a whole-screen region that wants moves and an open menu window, every move is an
    /// event for that menu window, wherever the pointer is, as on macOS. `None` when the move goes to
    /// `target` as usual: no such region or menu, or the menu is the target.
    pub(crate) fn open_menu_motion_target(&self, target: Option<WindowKey>) -> Option<WindowKey> {
        let client = self.owner_of(target)?;
        let wants = self.background.shapes.iter().any(|(&(owner, _), shape)| {
            owner == client && matches!(shape.region, Region::Screen) && shape.wants(MOUSE_MOVED)
        });
        let menu = open_menu_window(&self.stacking, &self.windows, self.sessions.active, client)?;
        (wants && Some(menu) != target).then_some(menu)
    }

    /// A button changed. On a press, apps whose region is under the pointer and want it get the
    /// event unless the window that received it is theirs; it is for that window. A release goes
    /// to the apps that got the press and want it, for the same window if it still exists, even if
    /// the pointer has left their region since.
    pub(crate) fn background_button(
        &mut self,
        action: InputAction,
        target: Option<WindowKey>,
        fx: &mut Effects,
    ) {
        let owner = self.owner_of(target);
        let (button, down) = match action {
            InputAction::Button { button, down } => (button, down),
            _ => (MouseButton::Left, true),
        };
        let mut sent: Vec<(ConnectionId, Option<WindowKey>)> = Vec::new();
        for (&(client, _), shape) in &self.background.shapes {
            let tag = if down {
                shape.inside.then_some(target)
            } else {
                self.background
                    .pressed
                    .iter()
                    .find(|&&(held, owner, _)| held == button && owner == client)
                    .map(|&(_, _, tag)| tag.filter(|&key| self.windows.contains(key)))
            };
            if let Some(tag) = tag
                && owner != Some(client)
                && !sent.iter().any(|&(other, _)| other == client)
                && event_type(action, None).is_some_and(|event| shape.wants(event))
            {
                sent.push((client, tag));
            }
        }
        if matches!(action, InputAction::Button { .. }) {
            self.background
                .pressed
                .retain(|&(held, _, _)| held != button);
            if down {
                self.background
                    .pressed
                    .extend(sent.iter().map(|&(client, tag)| (button, client, tag)));
            }
        }
        for (client, tag) in sent {
            self.send_background(client, action, tag, fx);
        }
    }

    fn owner_of(&self, target: Option<WindowKey>) -> Option<ConnectionId> {
        target
            .and_then(|key| self.windows.get(key))
            .map(|win| win.owner)
    }

    /// Deliver an event to `client` for the window `tag`, or for no window.
    fn send_background(
        &self,
        client: ConnectionId,
        action: InputAction,
        tag: Option<WindowKey>,
        fx: &mut Effects,
    ) {
        let Some(pid) = self.sessions.pid_of(client) else {
            return;
        };
        let mut event = self.input_event(action);
        if let Some(key) = tag
            && let Some(owner) = self.owner_of(Some(key))
        {
            self.tag_input(&mut event, key, owner);
        }
        fx.send(client, pid, ServerMessage::Input(event));
    }
}
