//! Background event masks and shapes: events an app asked for while the
//! pointer is over a region, wherever the windows are.

use std::collections::BTreeMap;

use sugarplum_models::{ConnectionId, DesktopPoint, DesktopRect, MouseButton, WindowId};
use sugarplum_protocol::{InputAction, ServerMessage};

use crate::{Backings, Effects, WindowKey, WindowServer};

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

/// What one app set with `SLSSetBackgroundEventMaskAndShape`.
#[derive(Debug)]
struct Shape {
    mask: u32,
    rects: Vec<DesktopRect>,
    /// Whether the pointer was over the shape the last time it was looked at.
    inside: bool,
}

impl Shape {
    fn contains(&self, point: DesktopPoint) -> bool {
        self.rects.iter().any(|rect| {
            let dx = i64::from(point.x) - i64::from(rect.origin.x);
            let dy = i64::from(point.y) - i64::from(rect.origin.y);
            (0..i64::from(rect.size.width)).contains(&dx)
                && (0..i64::from(rect.size.height)).contains(&dy)
        })
    }

    const fn wants(&self, event_type: u32) -> bool {
        event_type < u32::BITS && self.mask & (1 << event_type) != 0
    }
}

/// Every app's background event shapes, by connection and `cid`.
#[derive(Debug, Default)]
pub(crate) struct Background {
    shapes: BTreeMap<(ConnectionId, u32), Shape>,
    /// Which apps were sent each button's press, so its release reaches them wherever the pointer
    /// has gone.
    pressed: Vec<(MouseButton, ConnectionId)>,
}

impl Background {
    pub fn remove_client(&mut self, client: ConnectionId) {
        self.shapes.retain(|&(owner, _), _| owner != client);
        self.pressed.retain(|&(_, owner)| owner != client);
    }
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
    /// With no `rects`, the shape already set stays.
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
            rects: rects.unwrap_or_else(|| old.map(|shape| shape.rects).unwrap_or_default()),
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
            self.send_background(client, action, None, fx);
        }
    }

    /// After the pointer moved: crossings of every shape, and moves the shapes
    /// want that the window under the pointer does not deliver itself.
    pub(crate) fn background_motion(
        &mut self,
        position: DesktopPoint,
        target: Option<WindowKey>,
        fx: &mut Effects,
    ) {
        let owner = self.owner_of(target);
        let pressed = self.pointer.snapshot(None).first_pressed();
        let mut events: Vec<(ConnectionId, InputAction)> = Vec::new();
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
                    events.push((client, action));
                }
            }
            if inside
                && owner != Some(client)
                && event_type(InputAction::Motion, pressed).is_some_and(|event| shape.wants(event))
                && !events.contains(&(client, InputAction::Motion))
            {
                events.push((client, InputAction::Motion));
            }
        }
        for (client, action) in events {
            self.send_background(client, action, target, fx);
        }
    }

    /// A button changed. On a press, apps whose shape is under the pointer and want it get the
    /// event unless the window that received it is theirs. A release goes to the apps that got
    /// the press and want it, even if the pointer has left their shape since.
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
        let mut sent: Vec<ConnectionId> = Vec::new();
        for (&(client, _), shape) in &self.background.shapes {
            let eligible = if down {
                shape.inside
            } else {
                self.background.pressed.contains(&(button, client))
            };
            if eligible
                && owner != Some(client)
                && !sent.contains(&client)
                && event_type(action, None).is_some_and(|event| shape.wants(event))
            {
                sent.push(client);
            }
        }
        if matches!(action, InputAction::Button { .. }) {
            self.background.pressed.retain(|&(held, _)| held != button);
            if down {
                self.background
                    .pressed
                    .extend(sent.iter().map(|&client| (button, client)));
            }
        }
        for client in sent {
            self.send_background(client, action, target, fx);
        }
    }

    fn owner_of(&self, target: Option<WindowKey>) -> Option<ConnectionId> {
        target
            .and_then(|key| self.windows.get(key))
            .map(|win| win.owner)
    }

    /// Deliver an event to `client`, in the window under the pointer if the
    /// client owns it and otherwise in none.
    fn send_background(
        &self,
        client: ConnectionId,
        action: InputAction,
        target: Option<WindowKey>,
        fx: &mut Effects,
    ) {
        let Some(pid) = self.sessions.pid_of(client) else {
            return;
        };
        let wid = target
            .filter(|&key| self.owner_of(Some(key)) == Some(client))
            .map_or(WindowId::NONE, |key| key.1);
        let mut event = self.input_event(action);
        event.wid = wid;
        fx.send(client, pid, ServerMessage::Input(event));
    }
}
