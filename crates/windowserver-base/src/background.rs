//! Background event masks and shapes: events an app asked for while the
//! pointer is over a region, wherever the windows are.

use std::collections::BTreeMap;

use sugarplum_models::{
    ConnectionId, DesktopPoint, DesktopRect, EventMask, EventType, MouseButton, WindowLevel,
};

use crate::input::Target;
use crate::scene::Scene;
use crate::{Backings, Event, InputAction, Outgoing, Window, WindowKey, WindowServer};

/// Where the pointer must be for an app to get its background events.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum BackgroundRegion {
    /// Anywhere on the screen: the app has no shape.
    #[default]
    Screen,
    /// Inside any of these rectangles, such as the Dock's. With none of them it is nowhere.
    Rects(Vec<DesktopRect>),
}

/// What one app set with `SLSSetBackgroundEventMask` and `SLSSetBackgroundEventMaskAndShape`.
#[derive(Debug)]
struct Shape {
    /// The events it wants, which can be none: the region is kept for the next mask.
    mask: EventMask,
    region: BackgroundRegion,
    /// Whether the pointer was over the region the last time it was looked at.
    inside: bool,
}

impl Shape {
    fn contains(&self, point: DesktopPoint) -> bool {
        match &self.region {
            BackgroundRegion::Screen => true,
            BackgroundRegion::Rects(rects) => rects.iter().any(|rect| {
                let dx = i64::from(point.x) - i64::from(rect.origin.x);
                let dy = i64::from(point.y) - i64::from(rect.origin.y);
                (0..i64::from(rect.size.width)).contains(&dx)
                    && (0..i64::from(rect.size.height)).contains(&dy)
            }),
        }
    }

    /// Whether the mask has `event`.
    const fn wants(&self, event: EventType) -> bool {
        self.mask.intersects(event.mask())
    }
}

/// Every app's background event shapes, by connection.
#[derive(Debug, Default)]
pub(crate) struct Background {
    shapes: BTreeMap<ConnectionId, Shape>,
    /// Which apps were sent each button's press and for which window, so its release reaches them
    /// wherever the pointer has gone.
    pressed: Vec<(MouseButton, ConnectionId, Option<Target>)>,
}

impl Background {
    /// Set the background events an app wants, and where it wants them. With no `region` the one it has stays, whatever its
    /// mask was: the whole screen until it sets another.
    ///
    /// Returns the crossing that the app is to be told of, if its mask asks for it: it is sent [`InputAction::Entered`] for a
    /// shape set under the pointer, as if the pointer had just arrived, and [`InputAction::Exited`] if the pointer was over
    /// the old one and is not over this one.
    pub fn set_shape(
        &mut self,
        client: ConnectionId,
        mask: EventMask,
        region: Option<BackgroundRegion>,
        pointer: DesktopPoint,
    ) -> Option<InputAction> {
        let old = self.shapes.remove(&client);
        // An app that wanted nothing was told of no crossing.
        let was = old
            .as_ref()
            .is_some_and(|shape| shape.inside && !shape.mask.is_empty());
        let mut shape = Shape {
            mask,
            region: region
                .or_else(|| old.map(|old| old.region))
                .unwrap_or_default(),
            inside: false,
        };
        shape.inside = shape.contains(pointer);
        let action = if shape.inside {
            InputAction::Entered
        } else {
            InputAction::Exited
        };
        let told =
            shape.inside != was && event_type(action, None).is_some_and(|event| shape.wants(event));
        self.shapes.insert(client, shape);
        told.then_some(action)
    }

    pub fn remove_client(&mut self, client: ConnectionId) {
        self.shapes.remove(&client);
        self.pressed.retain(|&(_, owner, _)| owner != client);
    }
}

/// The topmost window of `client` at the pop-up menu level that is on screen: its open menu.
fn open_menu_window(scene: &Scene, client: ConnectionId) -> Option<WindowKey> {
    scene
        .visible()
        .rev()
        .find(|win| win.owner() == client && win.level() == WindowLevel::PopUpMenu)
        .map(Window::key)
}

/// The event type an action is, if background events can carry it.
const fn event_type(action: InputAction, pressed: Option<MouseButton>) -> Option<EventType> {
    Some(match action {
        InputAction::Entered => EventType::MOUSE_ENTERED,
        InputAction::Exited => EventType::MOUSE_EXITED,
        InputAction::Motion => EventType::motion(pressed),
        InputAction::Button { button, down } => EventType::button(button, down),
        InputAction::Key { .. } => return None,
    })
}

impl<B: Backings> WindowServer<B> {
    /// After the pointer moved: crossings of every shape, and moves the shapes
    /// want that the window under the pointer does not deliver itself.
    ///
    /// Moves for an app that set no shape go to its open menu window, if it has one. Others are
    /// for the window under the pointer.
    pub(crate) fn background_motion(
        &mut self,
        position: DesktopPoint,
        target: Option<Target>,
        fx: &mut Outgoing,
    ) {
        let owner = self.owner_of(target);
        let pressed = self.pointer.snapshot(None).first_pressed();
        let mut events: Vec<(ConnectionId, InputAction, Option<Target>)> = Vec::new();
        for (&client, shape) in &mut self.background.shapes {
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
            {
                let menu = match shape.region {
                    BackgroundRegion::Screen => open_menu_window(&self.scene, client),
                    BackgroundRegion::Rects(_) => None,
                };
                events.push((
                    client,
                    InputAction::Motion,
                    menu.map(Target::Window).or(target),
                ));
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
    pub(crate) fn open_menu_motion_target(&self, target: Option<Target>) -> Option<WindowKey> {
        let client = self.owner_of(target)?;
        let wants = self.background.shapes.get(&client).is_some_and(|shape| {
            matches!(shape.region, BackgroundRegion::Screen) && shape.wants(EventType::MOUSE_MOVED)
        });
        let menu = open_menu_window(&self.scene, client)?;
        (wants && Some(Target::Window(menu)) != target).then_some(menu)
    }

    /// A button changed. On a press, apps whose region is under the pointer and want it get the
    /// event unless the window that received it is theirs; it is for that window. A release goes
    /// to the apps that got the press and want it, for the same window if it still exists, even if
    /// the pointer has left their region since.
    pub(crate) fn background_button(
        &mut self,
        action: InputAction,
        target: Option<Target>,
        fx: &mut Outgoing,
    ) {
        let owner = self.owner_of(target);
        let (button, down) = match action {
            InputAction::Button { button, down } => (button, down),
            _ => (MouseButton::Left, true),
        };
        let mut sent: Vec<(ConnectionId, Option<Target>)> = Vec::new();
        for (&client, shape) in &self.background.shapes {
            let tag = if down {
                shape.inside.then_some(target)
            } else {
                self.background
                    .pressed
                    .iter()
                    .find(|&&(held, owner, _)| held == button && owner == client)
                    .map(|&(_, _, tag)| tag.filter(|&tag| self.target_owner(tag).is_some()))
            };
            if let Some(tag) = tag
                && owner != Some(client)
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

    fn owner_of(&self, target: Option<Target>) -> Option<ConnectionId> {
        target.and_then(|target| self.target_owner(target))
    }

    /// Deliver an event to `client` for the target `tag`, or for no window.
    pub(crate) fn send_background(
        &self,
        client: ConnectionId,
        action: InputAction,
        tag: Option<Target>,
        fx: &mut Outgoing,
    ) {
        let Some(pid) = self.connections.pid_of(client) else {
            return;
        };
        let mut event = self.input_event(action);
        if let Some(tag) = tag
            && let Some(owner) = self.owner_of(Some(tag))
        {
            self.tag_input(&mut event, tag, owner);
        }
        fx.events.push(Event::Input {
            to: client,
            pid,
            event,
        });
    }
}
