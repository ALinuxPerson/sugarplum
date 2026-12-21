//! Memory objects WindowServer asks the relay to own.
//!
//! Apple's client maps memory that the server hands out as port rights. Darling shares memory entries between
//! processes but not with a file on the host, so the relay owns these pages and WindowServer reads and writes
//! them over the socket. The relay does not know what the pages hold. An object belongs to the socket it was
//! made on: the control socket's objects are session-wide, a connection's are its own and go with it.

use std::collections::HashMap;

use sugarplum_models::{PortHandle, Seq};
use sugarplum_protocol::{ClientMessage, Encode, FRAME_LEN, Header};
use sugarplum_sys::mach::MemoryObject;

use super::{Arc, Inner, Origin, Socket, Write, lock};

/// The objects of one socket, by the handle WindowServer chose.
pub(super) type Objects = HashMap<PortHandle, MemoryObject>;

impl Inner {
    /// Make an object. The handle must be in the range WindowServer chooses from.
    pub(super) fn memory_create(&self, origin: Origin, handle: PortHandle, size: u32) {
        if !handle.is_memory() {
            tracing::warn!(%handle, ?origin, "memory handle outside the range WindowServer chooses from");
            return;
        }
        let object = match MemoryObject::create(size as usize) {
            Ok(object) => object,
            Err(error) => {
                tracing::warn!(%error, size, "could not make a memory object");
                return;
            }
        };
        tracing::info!(%handle, requested = size, size = object.size(), ?origin, "created a memory object");
        let mut state = lock(&self.state);
        if let Some(objects) = state.objects(origin)
            && objects.insert(handle, object).is_some()
        {
            tracing::warn!(%handle, "replaced a memory object");
        }
    }

    /// Write bytes into an object.
    pub(super) fn memory_write(
        &self,
        origin: Origin,
        handle: PortHandle,
        offset: u32,
        bytes: &[u8],
    ) {
        let mut state = lock(&self.state);
        let result = state
            .objects(origin)
            .and_then(|objects| objects.get(&handle))
            .map(|object| object.write(offset as usize, bytes));
        match result {
            Some(Ok(())) => {
                tracing::debug!(%handle, offset, len = bytes.len(), "wrote a memory object")
            }
            Some(Err(error)) => tracing::warn!(%handle, %error, "memory write refused"),
            None => tracing::warn!(%handle, ?origin, "memory write to an unknown object"),
        }
    }

    /// Read bytes out of an object and send them back on the socket the request came on. An unknown object or
    /// a range outside it is answered with an error and no bytes.
    pub(super) fn memory_read(
        &self,
        origin: Origin,
        socket: &Arc<Socket>,
        handle: PortHandle,
        offset: u32,
        len: u32,
        token: Seq,
    ) {
        let bytes = {
            let mut state = lock(&self.state);
            state
                .objects(origin)
                .and_then(|objects| objects.get(&handle))
                .map(|object| object.read(offset as usize, len as usize))
        };
        let bytes = match bytes {
            Some(Ok(bytes)) => Some(bytes),
            Some(Err(error)) => {
                tracing::warn!(%handle, %error, "memory read refused");
                None
            }
            None => {
                tracing::warn!(%handle, ?origin, "memory read of an unknown object");
                None
            }
        };
        let payload = bytes.unwrap_or_default();
        let frame: [u8; FRAME_LEN] = ClientMessage::MachMemoryData {
            ok: !payload.is_empty() || len == 0,
            len: payload.len() as u32,
        }
        .encode(Header {
            pid: Default::default(),
            seq: token,
        })
        .into();
        let mut writer = lock(&socket.writer);
        if let Err(error) = writer
            .write_all(&frame)
            .and_then(|()| writer.write_all(&payload))
        {
            tracing::warn!(%error, "could not answer a memory read");
        }
    }

    /// Drop an object.
    pub(super) fn memory_destroy(&self, origin: Origin, handle: PortHandle) {
        let mut state = lock(&self.state);
        let removed = state
            .objects(origin)
            .and_then(|objects| objects.remove(&handle));
        match removed {
            Some(_) => tracing::info!(%handle, ?origin, "destroyed a memory object"),
            None => tracing::warn!(%handle, ?origin, "destroy of an unknown memory object"),
        }
    }
}
