//! The scoreboard, which the server keeps the position of the pointer in.

use sugarplum_models::{ConnectionId, PortHandle};
use sugarplum_skylight_protocol::shmem::{CursorLocation, Page};

use crate::memory::Scoreboard;
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The scoreboard on `client`'s socket, made with the pointer where it is now if this is the first request for it.
    pub(super) fn scoreboard(
        &mut self,
        client: ConnectionId,
        fx: &mut Outgoing,
    ) -> Option<PortHandle> {
        if let Some(scoreboard) = self.memory.scoreboards.get(&client) {
            return Some(scoreboard.page);
        }
        let kind = Page::EventScoreboard;
        let cursor = CursorLocation(self.pointer_position());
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
    pub(crate) fn write_cursor_location(&mut self, fx: &mut Outgoing) {
        let cursor = CursorLocation(self.pointer_position());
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
}

#[cfg(test)]
mod tests {
    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::{DesktopPoint, EvdevCode, HostTime, PortKind};
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::RequestMessage;
    use sugarplum_skylight_protocol::shmem::GetEventShmem;

    use super::*;
    use crate::Input;
    use crate::skylight::request::tests::{
        call, effects, new_connection, reply_payload, retcode, sender, server,
    };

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
