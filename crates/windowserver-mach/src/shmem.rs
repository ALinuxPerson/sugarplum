//! Apple's routines that return the pages a client shares with the server. The relay makes the pages (see
//! [`crate::memory`]) zeroed, and of their fields the server writes only the pointer's position in the scoreboard.

use sugarplum_models::{ConnectionId, Pid, PortHandle};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::routine::ReplyMessage;
use sugarplum_skylight_protocol::shmem::{
    CursorLocation, GetDisplayShmemReply, GetEventShmemReply, GetRealtimeDisplayInfoShmemReply,
    Page,
};
use sugarplum_windowserver_base::Backings;

use crate::memory::Scoreboard;
use crate::request::{Answer, reply};
use crate::{MachWindowServer, Outgoing};

impl<B: Backings> MachWindowServer<B> {
    /// `GetEventShmem`: the scoreboard, and the process's own event source page.
    pub(super) fn event_pages(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        fx: &mut Outgoing,
    ) -> Answer {
        let scoreboard = self.scoreboard(client, fx);
        let event_source = self.page(client, pid, Page::EventSource, fx);
        let (Some(scoreboard), Some(event_source)) = (scoreboard, event_source) else {
            return Err(MigError::BadArguments);
        };
        reply(ReplyMessage::encode(&GetEventShmemReply {
            scoreboard,
            event_source,
        }))
    }

    /// The scoreboard on `client`'s socket, made with the pointer where it is now if this is the first request for it.
    fn scoreboard(&mut self, client: ConnectionId, fx: &mut Outgoing) -> Option<PortHandle> {
        if let Some(scoreboard) = self.memory.scoreboards.get(&client) {
            return Some(scoreboard.page);
        }
        let kind = Page::EventScoreboard;
        let cursor = CursorLocation(self.server.pointer_position());
        let page = self.new_memory(client, kind.size(), kind.access(), fx)?;
        self.write_cursor(client, page, cursor, fx);
        let scoreboard = Scoreboard { page, cursor };
        self.memory.scoreboards.insert(client, scoreboard);
        Some(page)
    }

    /// Write the pointer's position to one scoreboard, `page` on `socket`.
    fn write_cursor(
        &self,
        socket: ConnectionId,
        page: PortHandle,
        cursor: CursorLocation,
        fx: &mut Outgoing,
    ) {
        let bytes = cursor.encode();
        #[expect(
            clippy::disallowed_methods,
            reason = "CORRECTNESS: `CursorLocation` gives both the offset in the scoreboard and the bytes Apple's SkyLight reads there, and both callers pass a page made as a scoreboard"
        )]
        self.memory_write_unvalidated(socket, page, CursorLocation::OFFSET, &bytes, fx);
    }

    /// Write the pointer's position to every scoreboard that holds another one, ahead of everything else in `fx`: an app reads
    /// it while it handles the event that moved the pointer. The order is not guaranteed. The write goes to the relay on its
    /// control socket and the wakeup on the app's own, which the relay reads on another thread, and an app that is awake
    /// fetches its events without a wakeup.
    pub(super) fn write_cursor_location(&mut self, fx: &mut Outgoing) {
        let cursor = CursorLocation(self.server.pointer_position());
        let mut moved = Vec::new();
        for (&socket, scoreboard) in &mut self.memory.scoreboards {
            if scoreboard.cursor != cursor {
                scoreboard.cursor = cursor;
                moved.push((socket, scoreboard.page));
            }
        }
        let after = std::mem::take(&mut fx.deliveries);
        for (socket, page) in moved {
            self.write_cursor(socket, page, cursor, fx);
        }
        fx.deliveries.extend(after);
    }

    /// `GetDisplayShmem`: the process's three display pages.
    pub(super) fn display_pages(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        fx: &mut Outgoing,
    ) -> Answer {
        let state = self.page(client, pid, Page::DisplayState, fx);
        let read_only_info = self.page(client, pid, Page::DisplayReadOnlyInfo, fx);
        let callbacks = self.page(client, pid, Page::DisplayCallbacks, fx);
        let (Some(state), Some(read_only_info), Some(callbacks)) =
            (state, read_only_info, callbacks)
        else {
            return Err(MigError::BadArguments);
        };
        reply(ReplyMessage::encode(&GetDisplayShmemReply {
            state,
            read_only_info,
            callbacks,
        }))
    }

    /// `GetRealtimeDisplayInfoShmem`: the process's page of realtime display information.
    pub(super) fn realtime_display_info(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        fx: &mut Outgoing,
    ) -> Answer {
        let info = self
            .page(client, pid, Page::RealtimeDisplayInfo, fx)
            .ok_or(MigError::BadArguments)?;
        reply(ReplyMessage::encode(&GetRealtimeDisplayInfoShmemReply {
            info,
        }))
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::{DesktopPoint, EvdevCode, HostTime, MemoryAccess, PortHandle, PortKind};
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::RequestMessage;
    use sugarplum_skylight_protocol::shmem::GetEventShmem;
    use sugarplum_windowserver_base::Input;

    use super::*;
    use crate::request::tests::{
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

    /// Where each write of the effects goes, in order, with its bytes.
    fn writes(fx: &Outgoing) -> Vec<(ConnectionId, PortHandle, u32, &[u8])> {
        let writes = fx.deliveries.iter().filter_map(|d| match &d.message {
            ServerMessage::MachMemoryWrite {
                handle,
                offset,
                bytes,
            } => Some((d.to, *handle, *offset, &bytes[..])),
            _ => None,
        });
        writes.collect()
    }

    #[test]
    fn the_scoreboard_has_the_pointers_position_from_the_start_and_after_each_move() {
        // (640, 400), (100, 12) and (7, 0) as two little-endian `f32`s.
        const START: [u8; 8] = [0, 0, 0x20, 0x44, 0, 0, 0xc8, 0x43];
        const MOVED: [u8; 8] = [0, 0, 0xc8, 0x42, 0, 0, 0x40, 0x41];
        const DRAGGED: [u8; 8] = [0, 0, 0xe0, 0x40, 0, 0, 0, 0];
        let at = |x, y| Input::Motion(DesktopPoint::new(x, y));
        let button = |down| Input::Button {
            code: EvdevCode(0x110),
            down,
        };
        let mut server = server();
        let relays = [(); 2].map(|()| server.connect().unwrap());
        // No scoreboard, nothing to write.
        assert_eq!(writes(&server.input(at(1, 1), HostTime::default())), []);
        server.place_pointer(DesktopPoint::new(640, 400));
        let request = RequestMessage::encode(&GetEventShmem);
        let page = PortHandle::memory(0).unwrap();
        for relay in relays {
            let fx = effects(
                &mut server,
                relay,
                sender(300, 1),
                PortKind::Session,
                &request,
            );
            assert_eq!(writes(&fx), [(relay, page, 0, &START[..])]);
        }
        for (input, bytes) in [
            (at(640, 400), None),
            (at(100, 12), Some(MOVED)),
            (at(100, 12), None),
            (button(true), None),
            (at(7, 0), Some(DRAGGED)),
            (button(false), None),
        ] {
            let fx = server.input(input, HostTime::default());
            let expected: Vec<_> = bytes
                .iter()
                .flat_map(|bytes| relays.map(|relay| (relay, page, 0, &bytes[..])))
                .collect();
            assert_eq!(writes(&fx), expected, "{input:?}");
        }
        // The page of a relay that is gone is not written to.
        let _ = server.disconnect(relays[0]);
        let fx = server.input(at(100, 12), HostTime::default());
        assert_eq!(writes(&fx), [(relays[1], page, 0, &MOVED[..])]);
    }

    #[test]
    fn the_scoreboard_outlives_the_process_that_asked_first() {
        let mut server = server();
        let control = server.connect().unwrap();
        let app = server.connect().unwrap();
        let connected = call(
            &mut server,
            app,
            sender(300, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        assert_eq!(retcode(&connected), 0);
        let request = RequestMessage::encode(&GetEventShmem);
        let scoreboard_of = |server: &mut _, pid| {
            let fx = effects(server, control, sender(pid, 2), PortKind::Session, &request);
            let reply = reply_payload(fx.deliveries.last().unwrap());
            Message::parse(reply).unwrap().port(0)
        };
        let first = scoreboard_of(&mut server, 300);
        assert_eq!(scoreboard_of(&mut server, 301), first);
        let _ = server.disconnect(app);
        assert_eq!(scoreboard_of(&mut server, 302), first);
        let fx = server.input(
            Input::Motion(DesktopPoint::new(100, 12)),
            HostTime::default(),
        );
        assert_eq!(writes(&fx).len(), 1);
    }
}
