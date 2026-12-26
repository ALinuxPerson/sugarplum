//! What happened, as messages of the socket protocol, for the clients that speak it.

use sugarplum_models::{ConnectionId, DesktopRect, Pid, WindowId};
use sugarplum_protocol::{Geometry, ServerMessage};
use sugarplum_windowserver_base::{InputAction, InputEvent};

use crate::Outgoing;

pub(crate) fn send_input(out: &mut Outgoing, to: ConnectionId, pid: Pid, event: &InputEvent) {
    use sugarplum_protocol::InputAction as Sent;
    let action = match event.action {
        InputAction::Key { code, down } => Sent::Key { code, down },
        InputAction::Button { button, down } => Sent::Button { button, down },
        InputAction::Motion => Sent::Motion,
        InputAction::Entered => Sent::Entered,
        InputAction::Exited => Sent::Exited,
    };
    let event = sugarplum_protocol::InputEvent {
        wid: event.wid,
        owner: event.owner,
        position: event.position,
        window_position: event.window_position,
        modifiers: event.modifiers,
        action,
        snapshot: event.snapshot,
    };
    out.send(to, pid, ServerMessage::Input(event));
}

pub(crate) fn send_activation(out: &mut Outgoing, to: ConnectionId, pid: Pid, active: bool) {
    out.send(to, pid, ServerMessage::AppActivate { active });
}

pub(crate) fn send_status_frame(
    out: &mut Outgoing,
    to: ConnectionId,
    (pid, wid): (Pid, WindowId),
    rect: DesktopRect,
) {
    out.send(to, pid, ServerMessage::StatusFrame(Geometry { wid, rect }));
}
