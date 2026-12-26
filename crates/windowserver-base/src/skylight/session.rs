//! Apple's session-level routines: which notifications a connection wants, the application a client registers, the front
//! process, and the state of the displays.
//!
//! What the server tells of the display, and the seeds of its configuration, are in `display_state`.

mod applications;
mod display_state;
mod displays;
mod dock;
mod environment;
mod helpers;
mod menu_bar;
mod notifications;
mod spaces;

pub(crate) use display_state::system_state;

#[cfg(test)]
mod tests {
    use sugarplum_skylight_protocol::routine::ReplyMessage;
    use sugarplum_skylight_protocol::session::{
        GetDockRectWithReason, GetDockRectWithReasonReply, GetSpaceManagementMode,
        GetSpaceManagementModeReply,
    };

    use crate::skylight::request::tests::{ask, new_client, sender, server};

    #[test]
    fn the_dock_and_session_answers_come_from_the_servers_state() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let dock = server.dock_place();
        let reply = ask(&mut server, client, sender(30, 2), &GetDockRectWithReason);
        let expected = ReplyMessage::encode(&GetDockRectWithReasonReply {
            rect: dock.rect,
            reason: dock.reason,
            orientation: dock.orientation,
        });
        assert_eq!(reply, expected);
        let reply = ask(&mut server, client, sender(30, 3), &GetSpaceManagementMode);
        assert_eq!(
            reply,
            ReplyMessage::encode(&GetSpaceManagementModeReply { mode: 1 })
        );
    }
}
