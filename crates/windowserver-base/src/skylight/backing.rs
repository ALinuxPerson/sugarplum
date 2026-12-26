//! The backing of a window of Apple's client: the memory the client maps and draws into, what it says it drew
//! (`FlushRegion`), and the frame the server makes of that.
//!
//! The server has the relay make two objects for a window on its owner's connection, only when asked: an info page whose
//! first word is a generation, mapped read-only, and the pixels, mapped read-write. The client compares the generation on
//! every lock of the backing and asks for the pixels again when it changed, which is how a resize reaches it. A flush is
//! answered by reading the flushed rows out of the pixel object; they are kept in the window's [`Backings`] and published
//! as a frame, as one that a presenter sends is.

pub(super) mod helpers;

use sugarplum_models::{ConnectionId, MemoryAccess, Pid, ReturnCode, WindowId};
use sugarplum_skylight_protocol::backing::{
    BackingCall, FlushRegion, GetWindowBackingInfoReply, GetWindowBackingPortReply,
    SynchronizeWindowBackingStore,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::replies::done;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};

use crate::limits::{
    MAX_BACKING_BYTES_PER_CONNECTION, MAX_BACKING_BYTES_PER_WINDOW,
    MAX_BACKING_READS_PER_CONNECTION,
};
use crate::skylight::backing::helpers::{PAGE_SIZE, flushed_rows, object_size};
use crate::skylight::helpers::Answer;
use crate::{Backings, Outgoing, WindowServer};

impl<B: Backings> WindowServer<B> {
    pub(crate) fn backing_call(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        call: BackingCall,
        fx: &mut Outgoing,
    ) -> Answer {
        match call {
            BackingCall::Synchronize(request) => {
                // The barrier: the client draws again once it has this reply. The relay copies the bytes of a read before
                // it handles the next message of the same socket, so every read sent ahead of the reply is done by then.
                // Rows held back at the read bound are therefore asked for now, unless the connection already has twice
                // the bound outstanding, which no client that waits for its flushes gets near.
                if self.memory.outstanding(client) < 2 * MAX_BACKING_READS_PER_CONNECTION
                    && let Some(rows) = self.memory.take_deferred(client, (pid, request.wid))
                {
                    self.send_backing_read(client, (pid, request.wid), rows, fx);
                }
                // Always 0, for a window that does not exist too.
                Ok(Some(done::<SynchronizeWindowBackingStore>()))
            }
            BackingCall::Info(request) => self.backing_info(client, pid, request.wid, fx),
            BackingCall::Port(request) => self.backing_port(client, pid, request.wid, fx),
            BackingCall::Flush(request) => {
                self.flush_region(client, pid, &request, fx);
                // No reply port in any of the 58 recorded requests.
                Ok(None)
            }
        }
    }

    /// `GetWindowBackingInfo`: the window's info page, made on first use. Only the owner gets it: the handle belongs to the
    /// owner's socket. Apple has no such check.
    fn backing_info(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        wid: WindowId,
        fx: &mut Outgoing,
    ) -> Answer {
        let id = sugarplum_skylight_protocol::backing::GetWindowBackingInfo::ID;
        let failure = Ok(Some(status_reply(id, ReturnCode::CG_FAILURE)));
        let Some(win) = self.owned_window(client, (pid, wid)) else {
            return failure;
        };
        let size = win.pixel_size();
        let backing = win.client_backing;
        let info = match backing.info {
            Some(info) => info,
            None => {
                let Some(info) = self.new_memory(client, PAGE_SIZE, MemoryAccess::ReadOnly, fx)
                else {
                    return failure;
                };
                self.write_generation(client, info, backing.generation, fx);
                info
            }
        };
        if let Some(win) = self.windows.get_mut((pid, wid)) {
            win.client_backing.info = Some(info);
            win.client_backing.size = size;
        }
        Ok(Some(ReplyMessage::encode(&GetWindowBackingInfoReply {
            info,
        })))
    }

    /// `GetWindowBackingPort`: the window's pixels, made for its current pixel size on first use. Only the owner may write
    /// them.
    fn backing_port(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        wid: WindowId,
        fx: &mut Outgoing,
    ) -> Answer {
        let id = sugarplum_skylight_protocol::backing::GetWindowBackingPort::ID;
        let failure = Ok(Some(status_reply(id, ReturnCode::CG_FAILURE)));
        let Some(win) = self.owned_window(client, (pid, wid)) else {
            return failure;
        };
        let size = win.pixel_size();
        let has_alpha = win.has_alpha();
        let existing = win.client_backing.pixels;
        if size.is_empty() {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "no backing for a window of no size"
            );
            return failure;
        }
        let (row_bytes, bytes) = object_size(size);
        let held: u64 = self
            .windows
            .iter()
            .filter(|win| win.owner() == client && win.wid() != wid)
            .map(|win| win.client_backing)
            .filter(|backing| backing.pixels.is_some())
            .map(|backing| object_size(backing.size).1)
            .sum();
        if bytes > MAX_BACKING_BYTES_PER_WINDOW as u64
            || held.saturating_add(bytes) > MAX_BACKING_BYTES_PER_CONNECTION as u64
        {
            peer_warn!(
                self,
                client,
                "backing limit",
                cid = client.0,
                pid = pid.0,
                wid = wid.0,
                bytes,
                held,
                "window backing refused: over a limit"
            );
            return failure;
        }
        let pixels = match existing {
            Some(pixels) => pixels,
            None => {
                // At most the per-window limit, so it fits.
                let Some(pixels) =
                    self.new_memory(client, bytes as u32, MemoryAccess::ReadWrite, fx)
                else {
                    return failure;
                };
                pixels
            }
        };
        if let Some(win) = self.windows.get_mut((pid, wid)) {
            win.client_backing.pixels = Some(pixels);
            win.client_backing.size = size;
        }
        Ok(Some(ReplyMessage::encode(&GetWindowBackingPortReply {
            pixels,
            size: bytes,
            row_bytes,
            has_alpha,
        })))
    }

    /// `FlushRegion`: read the rows the client drew. A window that is not the sender's, or has no pixels, or whose frames
    /// the readback library publishes, is left alone.
    fn flush_region(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: &FlushRegion,
        fx: &mut Outgoing,
    ) {
        let wid = request.wid;
        let Some(win) = self.owned_window(client, (pid, wid)) else {
            tracing::debug!(pid = pid.0, wid = wid.0, "flush of no window of the sender");
            return;
        };
        let backing = win.client_backing;
        if backing.presented {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "flush ignored: the readback library presents this window"
            );
            return;
        }
        if backing.pixels.is_none() {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "flush of a window with no backing"
            );
            return;
        }
        let Some(rows) = flushed_rows(
            request.shape.as_ref(),
            win.resolution(),
            backing.size.height,
        ) else {
            return;
        };
        if self.memory.outstanding(client) >= MAX_BACKING_READS_PER_CONNECTION {
            self.memory.defer(client, (pid, wid), rows);
        } else {
            self.send_backing_read(client, (pid, wid), rows, fx);
        }
    }
}
