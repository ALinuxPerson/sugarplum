//! Memory objects WindowServer has the Mach relay own, for the shared pages Apple's client maps.
//!
//! The relay makes the pages and hands out send rights to them; the state machine tells it, by messages on
//! the connection the pages belong to, what to make, write and drop, and what to read. An object made while
//! answering a request on the relay's control connection is session-wide; one made on a client's connection is that
//! client's and goes when it disconnects. Reads are answered later, by the relay, and are collected here.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

use rustc_hash::FxHashMap;
use sugarplum_ipc::ServerMessage;
use sugarplum_models::{ConnectionId, MemoryAccess, Pid, PortHandle, Seq};
use sugarplum_skylight_protocol::shmem::{CursorLocation, Page};

use crate::scene::BackingGeneration;
use crate::{Backings, Outgoing, WindowKey, WindowServer};

/// What a read of a window's pixel object is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BackingRead {
    /// The window.
    pub key: WindowKey,
    /// The backing's generation when the read was sent.
    pub generation: BackingGeneration,
    /// The rows asked for.
    pub rows: Range<u32>,
}

/// The scoreboard that one socket's clients map.
struct Scoreboard {
    /// The page.
    page: PortHandle,
    /// The pointer's position that was written to it last.
    cursor: CursorLocation,
}

/// The relay's memory objects as WindowServer knows them.
#[derive(Default)]
pub(crate) struct Memory {
    /// How many handles each connection has used.
    issued: FxHashMap<ConnectionId, u32>,
    /// The page objects made on a socket for a process, so that a page is made once for each process: the relay's control
    /// socket carries many processes' requests, and each process gets pages of its own, except for the scoreboard.
    pages: FxHashMap<(ConnectionId, Pid, Page), PortHandle>,
    /// The scoreboard made on each socket. Its processes share it, so it outlives them and goes with the socket: a relay asks
    /// for all of them on its control socket, so there is one for each relay.
    scoreboards: BTreeMap<ConnectionId, Scoreboard>,
    /// Reads asked for, which the relay has not answered yet, by the token that names each.
    reads: FxHashMap<(ConnectionId, Seq), BackingRead>,
    /// The latest token used.
    last_token: u32,
    /// Rows waiting for a read to be answered before they are asked for, one entry for each window, oldest first.
    deferred: FxHashMap<ConnectionId, VecDeque<(WindowKey, Range<u32>)>>,
}

impl Memory {
    /// Forget everything about a connection that closed: the relay drops its objects with its socket.
    pub fn forget(&mut self, client: ConnectionId) {
        self.issued.remove(&client);
        self.pages.retain(|&(owner, _, _), _| owner != client);
        self.scoreboards.remove(&client);
        self.reads.retain(|&(owner, _), _| owner != client);
        self.deferred.remove(&client);
    }

    /// Forget the pages made for a process. Returns each with the socket it was made on, by socket and then by handle.
    pub fn remove_pages(&mut self, pid: Pid) -> Vec<(ConnectionId, PortHandle)> {
        let removed = self.pages.extract_if(|&(_, owner, _), _| owner == pid);
        let mut removed: Vec<_> = removed
            .map(|((socket, _, _), handle)| (socket, handle))
            .collect();
        removed.sort_by_key(|&(socket, handle)| (socket, handle.0));
        removed
    }

    /// The page of the scoreboard made on a socket.
    pub fn scoreboard(&self, client: ConnectionId) -> Option<PortHandle> {
        self.scoreboards
            .get(&client)
            .map(|scoreboard| scoreboard.page)
    }

    /// Keep the scoreboard made on a socket, which holds the pointer at `cursor`.
    pub fn add_scoreboard(
        &mut self,
        client: ConnectionId,
        page: PortHandle,
        cursor: CursorLocation,
    ) {
        self.scoreboards.insert(client, Scoreboard { page, cursor });
    }

    /// Note that the pointer is at `cursor`. Returns the scoreboards that held another place, in connection order: the caller
    /// writes to them.
    pub fn move_cursor(&mut self, cursor: CursorLocation) -> Vec<(ConnectionId, PortHandle)> {
        let mut moved = Vec::new();
        for (&client, scoreboard) in &mut self.scoreboards {
            if scoreboard.cursor != cursor {
                scoreboard.cursor = cursor;
                moved.push((client, scoreboard.page));
            }
        }
        moved
    }

    /// How many reads a connection has not had answered.
    pub(crate) fn outstanding(&self, client: ConnectionId) -> usize {
        self.reads
            .keys()
            .filter(|&&(owner, _)| owner == client)
            .count()
    }

    /// The read that `token` names, which is now answered.
    pub(crate) fn answered(&mut self, client: ConnectionId, token: Seq) -> Option<BackingRead> {
        self.reads.remove(&(client, token))
    }

    /// Hold rows of a window back. A window's waiting rows are one range that covers all of them.
    pub(crate) fn defer(&mut self, client: ConnectionId, key: WindowKey, rows: Range<u32>) {
        let waiting = self.deferred.entry(client).or_default();
        match waiting.iter_mut().find(|(window, _)| *window == key) {
            Some((_, held)) => {
                *held = held.start.min(rows.start)..held.end.max(rows.end);
            }
            None => waiting.push_back((key, rows)),
        }
    }

    /// Take the rows held back for a window.
    pub(crate) fn take_deferred(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
    ) -> Option<Range<u32>> {
        let waiting = self.deferred.get_mut(&client)?;
        let at = waiting.iter().position(|(window, _)| *window == key)?;
        waiting.remove(at).map(|(_, rows)| rows)
    }

    /// Take the rows that have waited longest.
    pub(crate) fn next_deferred(
        &mut self,
        client: ConnectionId,
    ) -> Option<(WindowKey, Range<u32>)> {
        self.deferred.get_mut(&client)?.pop_front()
    }
}

impl<B: Backings> WindowServer<B> {
    /// The handle of `page` on `client`'s connection, asking the relay to make it, zeroed, the first time. `None` once the
    /// connection has used all its handles.
    pub(crate) fn page(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        page: Page,
        fx: &mut Outgoing,
    ) -> Option<PortHandle> {
        if let Some(&handle) = self.memory.pages.get(&(client, pid, page)) {
            return Some(handle);
        }
        // Each page has its own access: read-only only where the client is known to map it read-only (`Page::access`).
        let handle = self.new_memory(client, page.size(), page.access(), fx)?;
        self.memory.pages.insert((client, pid, page), handle);
        Some(handle)
    }

    /// Ask the relay to make a zeroed object of `size` bytes. `None` once the connection has used all its handles.
    pub(crate) fn new_memory(
        &mut self,
        client: ConnectionId,
        size: u32,
        access: MemoryAccess,
        fx: &mut Outgoing,
    ) -> Option<PortHandle> {
        let issued = self.memory.issued.entry(client).or_default();
        let handle = PortHandle::memory(*issued)?;
        *issued += 1;
        fx.send(
            client,
            ServerMessage::MachMemoryCreate {
                handle,
                size,
                access,
            },
        );
        Some(handle)
    }

    /// Write `bytes` at `offset` of an object on `client`'s connection.
    ///
    /// Nothing checks that something belongs at `offset` or that `bytes` make sense there: the relay only refuses a write that
    /// does not fit in the object. Apple's code in every app that maps the page trusts what it reads, so a wrong write can
    /// make those apps misbehave or crash. Write through a function that takes the page's typed value, or justify the call as
    /// `docs/RUST_STYLE.md` says.
    pub(crate) fn memory_write_unvalidated(
        &self,
        client: ConnectionId,
        handle: PortHandle,
        offset: u32,
        bytes: &[u8],
        fx: &mut Outgoing,
    ) {
        let write = ServerMessage::MachMemoryWrite {
            handle,
            offset,
            bytes: bytes.to_vec(),
        };
        fx.send(client, write);
    }

    /// Ask for `len` bytes at `offset` of an object. The answer comes back from the relay as a message
    /// ([`WindowServer::memory_data`]) that names the read by its token.
    pub(crate) fn memory_read(
        &mut self,
        client: ConnectionId,
        handle: PortHandle,
        offset: u32,
        len: u32,
        purpose: BackingRead,
        fx: &mut Outgoing,
    ) {
        self.memory.last_token = self.memory.last_token.wrapping_add(1).max(1);
        let token = Seq(self.memory.last_token);
        self.memory.reads.insert((client, token), purpose);
        let read = ServerMessage::MachMemoryRead {
            handle,
            offset,
            len,
            token,
        };
        fx.send(client, read);
    }

    /// Drop an object on `client`'s connection.
    pub(crate) fn memory_destroy(
        &self,
        client: ConnectionId,
        handle: PortHandle,
        fx: &mut Outgoing,
    ) {
        fx.send(client, ServerMessage::MachMemoryDestroy { handle });
    }

    /// Drop the pages made for a process whose last connection is gone: the relay is told to destroy each, on the socket
    /// that made it (unless that socket is gone too, which drops its objects with it).
    pub(crate) fn drop_pages(&mut self, pid: Pid, fx: &mut Outgoing) {
        for (socket, handle) in self.memory.remove_pages(pid) {
            if self.connections.contains(socket) {
                self.memory_destroy(socket, handle, fx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::DesktopPoint;

    use super::*;
    use crate::skylight::request::tests::server;

    #[test]
    fn a_new_place_of_the_pointer_is_for_each_open_scoreboard_that_holds_another() {
        let at = |x| CursorLocation(DesktopPoint::new(x, 0));
        let [first, second, late] = [1, 2, 3].map(ConnectionId);
        let page = |index| PortHandle::memory(index).unwrap();
        let mut memory = Memory::default();
        memory.add_scoreboard(second, page(1), at(5));
        memory.add_scoreboard(first, page(0), at(5));
        assert_eq!(memory.scoreboard(first), Some(page(0)));
        assert_eq!(memory.scoreboard(late), None);
        assert_eq!(memory.move_cursor(at(5)), []);
        let both = [(first, page(0)), (second, page(1))];
        assert_eq!(memory.move_cursor(at(6)), both);
        assert_eq!(memory.move_cursor(at(6)), []);
        // One that holds the new place already.
        memory.add_scoreboard(late, page(2), at(7));
        assert_eq!(memory.move_cursor(at(7)), both);
        memory.forget(first);
        assert_eq!(memory.scoreboard(first), None);
        assert_eq!(
            memory.move_cursor(at(8)),
            [(second, page(1)), (late, page(2))]
        );
    }

    #[test]
    fn a_process_that_left_has_its_pages_destroyed_on_each_open_socket() {
        let mut server = server();
        let sockets = [(); 2].map(|()| server.connect(None).unwrap());
        let closed = ConnectionId(1);
        let (left, stays) = (Pid(10), Pid(20));
        let page = |index| PortHandle::memory(index).unwrap();
        let pages = &mut server.memory.pages;
        for socket in [closed, sockets[1], sockets[0]] {
            pages.insert((socket, left, Page::EventSource), page(2));
            pages.insert((socket, stays, Page::EventSource), page(1));
            pages.insert((socket, left, Page::DisplayState), page(0));
        }
        let mut fx = Outgoing::default();
        server.drop_pages(left, &mut fx);
        let destroyed = fx.deliveries.iter().map(|sent| match sent.message {
            ServerMessage::MachMemoryDestroy { handle } => (sent.to, handle),
            ref other => panic!("{other:?}"),
        });
        let expected = sockets.map(|socket| [(socket, page(0)), (socket, page(2))]);
        assert_eq!(destroyed.collect::<Vec<_>>(), expected.concat());
        let kept = &server.memory.pages;
        assert_eq!(kept.len(), 3);
        assert!(kept.keys().all(|&(_, pid, _)| pid == stays));
    }
}
