//! Apple's routines that return the pages a client shares with the server. The relay makes the pages (see
//! [`crate::memory`]) zeroed, and of their fields the server writes only the pointer's position in the scoreboard.

mod helpers;

use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::shmem::{
    GetDisplayShmem, GetDisplayShmemReply, GetEventShmem, GetEventShmemReply,
    GetRealtimeDisplayInfoShmem, GetRealtimeDisplayInfoShmemReply, Page,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// The scoreboard, and the process's own event source page.
impl Handler for GetEventShmem {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let scoreboard = cx.server.scoreboard(cx.client, cx.fx);
        let event_source = cx.server.page(cx.client, cx.pid, Page::EventSource, cx.fx);
        Ok(GetEventShmemReply {
            scoreboard: scoreboard.ok_or(MigError::BadArguments)?,
            event_source: event_source.ok_or(MigError::BadArguments)?,
        })
    }
}

/// The process's three display pages.
impl Handler for GetDisplayShmem {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let mut page = |kind| cx.server.page(cx.client, cx.pid, kind, cx.fx);
        let state = page(Page::DisplayState);
        let read_only_info = page(Page::DisplayReadOnlyInfo);
        let callbacks = page(Page::DisplayCallbacks);
        Ok(GetDisplayShmemReply {
            state: state.ok_or(MigError::BadArguments)?,
            read_only_info: read_only_info.ok_or(MigError::BadArguments)?,
            callbacks: callbacks.ok_or(MigError::BadArguments)?,
        })
    }
}

/// The process's page of realtime display information.
impl Handler for GetRealtimeDisplayInfoShmem {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let info = cx
            .server
            .page(cx.client, cx.pid, Page::RealtimeDisplayInfo, cx.fx)
            .ok_or(MigError::BadArguments)?;
        Ok(GetRealtimeDisplayInfoShmemReply { info })
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::{MemoryAccess, PortHandle, PortKind};
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::RequestMessage;

    use super::*;
    use crate::skylight::request::tests::{
        call, effects, new_connection, reply_payload, retcode, sender, server,
    };

    #[test]
    fn a_processs_pages_are_dropped_with_its_last_connection() {
        // Before, pages were kept for the control socket for as long as it lived, whoever asked and however long ago.
        let mut server = server();
        let control = server.connect().unwrap();
        let conn = server.connect().unwrap();
        let reply = call(
            &mut server,
            conn,
            sender(300, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        assert_eq!(retcode(&reply), 0);
        let request = RequestMessage::encode(&GetEventShmem);
        let _ = effects(
            &mut server,
            control,
            sender(300, 2),
            PortKind::Session,
            &request,
        );
        let fx = server.disconnect(conn);
        let destroyed: Vec<_> = fx
            .deliveries
            .iter()
            .filter(|d| matches!(d.message, ServerMessage::MachMemoryDestroy { .. }))
            .map(|d| d.to)
            .collect();
        assert_eq!(
            destroyed,
            [control],
            "the event source page, on the socket that made it, and not the scoreboard"
        );
        // The same process asking again makes a new one.
        let fx = effects(
            &mut server,
            control,
            sender(300, 3),
            PortKind::Session,
            &request,
        );
        assert_eq!(fx.deliveries.len(), 2);
    }

    #[test]
    fn the_event_pages_are_made_once_and_named_in_the_reply() {
        let mut server = server();
        let control = server.connect().unwrap();
        let request = RequestMessage::encode(&GetEventShmem);
        let fx = effects(
            &mut server,
            control,
            sender(300, 1),
            PortKind::Session,
            &request,
        );
        let [create_a, _, create_b, reply] = &fx.deliveries[..] else {
            panic!(
                "expected two creates, a write and a reply, got {:?}",
                fx.deliveries
            );
        };
        let (a, b) = (
            PortHandle::memory(0).unwrap(),
            PortHandle::memory(1).unwrap(),
        );
        assert!(
            matches!(create_a.message, ServerMessage::MachMemoryCreate { handle, size: 0x400, access } if handle == a && access == Page::EventScoreboard.access())
        );
        assert!(
            matches!(create_b.message, ServerMessage::MachMemoryCreate { handle, size: 0x3c8, access } if handle == b && access == Page::EventSource.access())
        );
        let message = Message::parse(reply_payload(reply)).unwrap();
        assert_eq!((message.port(0), message.port(1)), (Some(a), Some(b)));
        assert_eq!(message.header.size, 52);
        // A second process on the same socket (the relay's control socket carries many) gets the same scoreboard and an event
        // source page of its own: a create, with the next handle, and a reply.
        let fx = effects(
            &mut server,
            control,
            sender(301, 2),
            PortKind::Session,
            &request,
        );
        let [_, reply] = &fx.deliveries[..] else {
            panic!("expected a create and a reply, got {:?}", fx.deliveries);
        };
        let c = PortHandle::memory(2).unwrap();
        let message = Message::parse(reply_payload(reply)).unwrap();
        assert_eq!((message.port(0), message.port(1)), (Some(a), Some(c)));
        // The first process asking again reuses its pages: only the reply goes out.
        let fx = effects(
            &mut server,
            control,
            sender(300, 6),
            PortKind::Session,
            &request,
        );
        let [reply] = &fx.deliveries[..] else {
            panic!("expected only the reply, got {:?}", fx.deliveries);
        };
        assert_eq!(
            Message::parse(reply_payload(reply)).unwrap().port(0),
            Some(a)
        );
        // The display pages and the realtime page take the next handles, three and one.
        let display = effects(
            &mut server,
            control,
            sender(300, 3),
            PortKind::Session,
            &RequestMessage::encode(&sugarplum_skylight_protocol::shmem::GetDisplayShmem),
        );
        assert_eq!(display.deliveries.len(), 4);
        // The display state is mapped read-write by the client (which asserts that the map succeeds), the other two
        // display pages read-only.
        let accesses: Vec<MemoryAccess> = display
            .deliveries
            .iter()
            .filter_map(|d| match d.message {
                ServerMessage::MachMemoryCreate { access, .. } => Some(access),
                _ => None,
            })
            .collect();
        assert_eq!(
            accesses,
            [
                MemoryAccess::ReadWrite,
                MemoryAccess::ReadOnly,
                MemoryAccess::ReadOnly
            ]
        );
        assert_eq!(Page::DisplayState.access(), MemoryAccess::ReadWrite);
        let info = effects(
            &mut server,
            control,
            sender(300, 4),
            PortKind::Session,
            &RequestMessage::encode(
                &sugarplum_skylight_protocol::shmem::GetRealtimeDisplayInfoShmem,
            ),
        );
        let handles: Vec<_> = info
            .deliveries
            .iter()
            .filter_map(|d| match d.message {
                ServerMessage::MachMemoryCreate { handle, size, .. } => Some((handle, size)),
                _ => None,
            })
            .collect();
        assert_eq!(handles, [(PortHandle::memory(6).unwrap(), 0x1408)]);
    }
}
