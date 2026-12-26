//! Memory objects WindowServer has the Mach relay own, for the shared pages Apple's client maps.
//!
//! The relay makes the pages and hands out send rights to them; the state machine tells it, by [`Delivery`]s on
//! the connection the pages belong to, what to make, write and drop, and what to read. An object made while
//! answering a request on the relay's control connection is session-wide; one made on a client's connection is that
//! client's and goes when it disconnects. Reads are answered later, by the relay, and are collected here.

use std::collections::{BTreeMap, VecDeque};
use std::ops::Range;

use rustc_hash::FxHashMap;
use sugarplum_mig::shmem::{CursorLocation, Page};
use sugarplum_models::{ConnectionId, MemoryAccess, Pid, PortHandle, Seq};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::{Backings, WindowKey};

use super::backing::BackingGeneration;
use crate::{Delivery, MachWindowServer, Outgoing};

/// What a read of a window's pixel object is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BackingRead {
    /// The window.
    pub key: WindowKey,
    /// The backing's generation when the read was sent.
    pub generation: BackingGeneration,
    /// The rows asked for.
    pub rows: Range<u32>,
}

/// The scoreboard that one socket's clients map.
pub(super) struct Scoreboard {
    /// The page.
    pub page: PortHandle,
    /// The pointer's position that was written to it last.
    pub cursor: CursorLocation,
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
    pub(super) scoreboards: BTreeMap<ConnectionId, Scoreboard>,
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

    /// How many reads a connection has not had answered.
    pub(super) fn outstanding(&self, client: ConnectionId) -> usize {
        self.reads
            .keys()
            .filter(|&&(owner, _)| owner == client)
            .count()
    }

    /// The read that `token` names, which is now answered.
    pub(super) fn answered(&mut self, client: ConnectionId, token: Seq) -> Option<BackingRead> {
        self.reads.remove(&(client, token))
    }

    /// Hold rows of a window back. A window's waiting rows are one range that covers all of them.
    pub(super) fn defer(&mut self, client: ConnectionId, key: WindowKey, rows: Range<u32>) {
        let waiting = self.deferred.entry(client).or_default();
        match waiting.iter_mut().find(|(window, _)| *window == key) {
            Some((_, held)) => {
                *held = held.start.min(rows.start)..held.end.max(rows.end);
            }
            None => waiting.push_back((key, rows)),
        }
    }

    /// Take the rows held back for a window.
    pub(super) fn take_deferred(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
    ) -> Option<Range<u32>> {
        let waiting = self.deferred.get_mut(&client)?;
        let at = waiting.iter().position(|(window, _)| *window == key)?;
        waiting.remove(at).map(|(_, rows)| rows)
    }

    /// Take the rows that have waited longest.
    pub(super) fn next_deferred(
        &mut self,
        client: ConnectionId,
    ) -> Option<(WindowKey, Range<u32>)> {
        self.deferred.get_mut(&client)?.pop_front()
    }
}

fn command(to: ConnectionId, message: ServerMessage, payload: Vec<u8>) -> Delivery {
    Delivery {
        to,
        pid: Pid::default(),
        message,
        payload,
    }
}

impl<B: Backings> MachWindowServer<B> {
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
        fx.deliveries.push(command(
            client,
            ServerMessage::MachMemoryCreate {
                handle,
                size,
                access,
            },
            Vec::new(),
        ));
        Some(handle)
    }

    /// Write `bytes` at `offset` of an object on `client`'s connection.
    ///
    /// Nothing checks that something belongs at `offset` or that `bytes` make sense there: the relay only refuses a write that
    /// does not fit in the object. Apple's code in every app that maps the page trusts what it reads, so a wrong write can
    /// make those apps misbehave or crash. Write through a function that takes the page's typed value, or justify the call as
    /// `docs/RUST_STYLE.md` says.
    pub(super) fn memory_write_unvalidated(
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
            len: bytes.len() as u32,
        };
        fx.deliveries.push(command(client, write, bytes.to_vec()));
    }

    /// Ask for `len` bytes at `offset` of an object. The answer comes back from the relay as a message
    /// ([`MachWindowServer::memory_data`]) that names the read by its token.
    pub(super) fn memory_read(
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
        fx.deliveries.push(command(client, read, Vec::new()));
    }

    /// Drop an object on `client`'s connection.
    pub(super) fn memory_destroy(
        &self,
        client: ConnectionId,
        handle: PortHandle,
        fx: &mut Outgoing,
    ) {
        fx.deliveries.push(command(
            client,
            ServerMessage::MachMemoryDestroy { handle },
            Vec::new(),
        ));
    }

    /// Drop the pages made for a process whose last connection is gone: the relay is told to destroy each, on the socket
    /// that made it (unless that socket is gone too, which drops its objects with it).
    pub(crate) fn drop_pages(&mut self, pid: Pid, fx: &mut Outgoing) {
        let mut dropped: Vec<_> = self
            .memory
            .pages
            .iter()
            .filter(|&(&(_, owner, _), _)| owner == pid)
            .map(|(&key, &handle)| (key, handle))
            .collect();
        dropped.sort_by_key(|&((socket, _, _), handle)| (socket, handle.0));
        for (key, handle) in dropped {
            self.memory.pages.remove(&key);
            if self.clients.contains(key.0) {
                fx.deliveries.push(command(
                    key.0,
                    ServerMessage::MachMemoryDestroy { handle },
                    Vec::new(),
                ));
            }
        }
    }
}
