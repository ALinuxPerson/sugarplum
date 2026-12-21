//! Memory objects WindowServer has the Mach relay own, for the shared pages Apple's client maps.
//!
//! The relay makes the pages and hands out send rights to them; the state machine tells it, by [`Delivery`]s on
//! the connection the pages belong to, what to make, write and drop, and what to read. An object made while
//! answering a request on the relay's control connection is session-wide; one made on a client's connection is that
//! client's and goes when it disconnects. Reads are answered later, by the relay, and are collected here.

use std::collections::HashMap;

use sugarplum_mig::shmem::Page;
use sugarplum_models::{ConnectionId, MemoryAccess, Pid, PortHandle, Seq};
use sugarplum_protocol::ServerMessage;

use crate::{Backings, Delivery, Effects, WindowServer};

/// A read the relay refused: the object is unknown or the range is outside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the relay refused the memory read")]
pub struct MemoryReadFailed;

/// The bytes of a memory read, or the refusal.
type ReadResult = Result<Vec<u8>, MemoryReadFailed>;

/// The relay's memory objects as WindowServer knows them.
#[derive(Default)]
pub(crate) struct Memory {
    /// How many handles each connection has used.
    issued: HashMap<ConnectionId, u32>,
    /// The page objects made on a socket for a process, so that a page is made once for each process: the relay's control
    /// socket carries many processes' requests, and each process gets pages of its own.
    pages: HashMap<(ConnectionId, Pid, Page), PortHandle>,
    /// Reads asked for, which the relay has not answered yet (`None`) or has (`Some`).
    reads: HashMap<(ConnectionId, Seq), Option<ReadResult>>,
    #[cfg(test)]
    next_token: u32,
}

impl Memory {
    /// Forget everything about a connection that closed: the relay drops its objects with its socket.
    pub fn forget(&mut self, client: ConnectionId) {
        self.issued.remove(&client);
        self.pages.retain(|&(owner, _, _), _| owner != client);
        self.reads.retain(|&(owner, _), _| owner != client);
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

impl<B: Backings> WindowServer<B> {
    /// The handle of `page` on `client`'s connection, asking the relay to make it (zeroed, then holding
    /// `contents` from its start) the first time. `None` once the connection has used all its handles.
    pub(crate) fn page(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        page: Page,
        contents: &[u8],
        fx: &mut Effects,
    ) -> Option<PortHandle> {
        if let Some(&handle) = self.memory.pages.get(&(client, pid, page)) {
            return Some(handle);
        }
        // Each page has its own access: read-only only where the client is known to map it read-only (`Page::access`).
        let handle = self.new_memory(client, page.size(), contents, page.access(), fx)?;
        self.memory.pages.insert((client, pid, page), handle);
        Some(handle)
    }

    /// Ask the relay to make an object of `size` bytes holding `contents` from its start.
    pub(crate) fn new_memory(
        &mut self,
        client: ConnectionId,
        size: u32,
        contents: &[u8],
        access: MemoryAccess,
        fx: &mut Effects,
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
        if !contents.is_empty() {
            let write = ServerMessage::MachMemoryWrite {
                handle,
                offset: 0,
                len: contents.len() as u32,
            };
            fx.deliveries
                .push(command(client, write, contents.to_vec()));
        }
        Some(handle)
    }

    /// Write `bytes` at `offset` of an object on `client`'s connection.
    #[cfg(test)]
    fn memory_write(
        &mut self,
        client: ConnectionId,
        handle: PortHandle,
        offset: u32,
        bytes: &[u8],
    ) -> Effects {
        let mut fx = Effects::default();
        let write = ServerMessage::MachMemoryWrite {
            handle,
            offset,
            len: bytes.len() as u32,
        };
        fx.deliveries.push(command(client, write, bytes.to_vec()));
        fx
    }

    /// Ask for `len` bytes at `offset` of an object. The answer comes back from the relay as a message and is
    /// kept for [`WindowServer::take_memory_read`]; the token names it.
    #[cfg(test)]
    fn memory_read(
        &mut self,
        client: ConnectionId,
        handle: PortHandle,
        offset: u32,
        len: u32,
    ) -> (Seq, Effects) {
        let mut fx = Effects::default();
        self.memory.next_token = self.memory.next_token.wrapping_add(1).max(1);
        let token = Seq(self.memory.next_token);
        self.memory.reads.insert((client, token), None);
        let read = ServerMessage::MachMemoryRead {
            handle,
            offset,
            len,
            token,
        };
        fx.deliveries.push(command(client, read, Vec::new()));
        (token, fx)
    }

    /// The answer to a read, once the relay has sent it: `None` while it is outstanding or unknown.
    #[cfg(test)]
    fn take_memory_read(
        &mut self,
        client: ConnectionId,
        token: Seq,
    ) -> Option<Result<Vec<u8>, MemoryReadFailed>> {
        let answered = self.memory.reads.get(&(client, token))?.is_some();
        answered
            .then(|| self.memory.reads.remove(&(client, token)))
            .flatten()
            .flatten()
    }

    /// Drop an object on `client`'s connection.
    #[cfg(test)]
    fn memory_destroy(&mut self, client: ConnectionId, handle: PortHandle) -> Effects {
        let mut fx = Effects::default();
        self.memory
            .pages
            .retain(|&(owner, _, _), &mut kept| owner != client || kept != handle);
        fx.deliveries.push(command(
            client,
            ServerMessage::MachMemoryDestroy { handle },
            Vec::new(),
        ));
        fx
    }

    /// Drop the pages made for a process whose last connection is gone: the relay is told to destroy each, on the socket
    /// that made it (unless that socket is gone too, which drops its objects with it).
    pub(crate) fn drop_pages(&mut self, pid: Pid, fx: &mut Effects) {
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
            if self.sessions.contains(key.0) {
                fx.deliveries.push(command(
                    key.0,
                    ServerMessage::MachMemoryDestroy { handle },
                    Vec::new(),
                ));
            }
        }
    }

    /// The relay's answer to a read.
    pub(crate) fn memory_data(&mut self, client: ConnectionId, token: Seq, ok: bool, bytes: &[u8]) {
        match self.memory.reads.get_mut(&(client, token)) {
            Some(slot @ None) => {
                *slot = Some(if ok {
                    Ok(bytes.to_vec())
                } else {
                    Err(MemoryReadFailed)
                });
            }
            _ => {
                peer_warn!(
                    self,
                    client,
                    "memory data for no read",
                    cid = client.0,
                    token = token.0,
                    "memory data for no read"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::DesktopSize;
    use sugarplum_protocol::{ClientMessage, Header};

    use super::*;
    use crate::{Config, WindowKey};

    struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    fn server() -> WindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::default(),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
            session_user: sugarplum_mig::connection::SessionUser::default(),
        };
        WindowServer::new(config, NoPixels)
    }

    #[test]
    fn memory_is_written_and_read_back_through_the_relay() {
        let mut server = server();
        let client = server.connect().unwrap();
        let handle = PortHandle::memory(0).unwrap();
        let fx = server.memory_write(client, handle, 4, b"abc");
        assert!(matches!(
            fx.deliveries[..],
            [Delivery { message: ServerMessage::MachMemoryWrite { offset: 4, len: 3, .. }, ref payload, .. }] if payload == b"abc"
        ));
        let (token, fx) = server.memory_read(client, handle, 4, 3);
        assert!(
            matches!(fx.deliveries[0].message, ServerMessage::MachMemoryRead { len: 3, token: t, .. } if t == token)
        );
        assert_eq!(
            server.take_memory_read(client, token),
            None,
            "not answered yet"
        );
        let data = ClientMessage::MachMemoryData { ok: true, len: 3 };
        let _ = server.handle(
            client,
            Header {
                pid: Pid(0),
                seq: token,
            },
            data,
            b"abc",
        );
        assert_eq!(
            server.take_memory_read(client, token),
            Some(Ok(b"abc".to_vec()))
        );
        assert_eq!(server.take_memory_read(client, token), None, "taken once");
        let (refused, _) = server.memory_read(client, handle, 1 << 20, 4);
        let data = ClientMessage::MachMemoryData { ok: false, len: 0 };
        let _ = server.handle(
            client,
            Header {
                pid: Pid(0),
                seq: refused,
            },
            data,
            &[],
        );
        assert_eq!(
            server.take_memory_read(client, refused),
            Some(Err(MemoryReadFailed))
        );
        let fx = server.memory_destroy(client, handle);
        assert!(matches!(
            fx.deliveries[0].message,
            ServerMessage::MachMemoryDestroy { .. }
        ));
    }
}
