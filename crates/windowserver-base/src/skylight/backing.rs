//! The backing of a window of Apple's client: the memory the client maps and draws into, what it says it drew
//! (`FlushRegion`), and the frame the server makes of that.
//!
//! The server has the relay make two objects for a window on its owner's connection, only when asked: an info page whose
//! first word is a generation, mapped read-only, and the pixels, mapped read-write. The client compares the generation on
//! every lock of the backing and asks for the pixels again when it changed, which is how a resize reaches it. A flush is
//! answered by reading the flushed rows out of the pixel object; they are kept in the window's [`Backings`] and published
//! as a frame, as one that a presenter sends is.

mod helpers;

use sugarplum_models::{MemoryAccess, ReturnCode};
use sugarplum_skylight_protocol::backing::{
    BackingCall, FlushRegion, GetWindowBackingInfo, GetWindowBackingInfoReply,
    GetWindowBackingPort, GetWindowBackingPortReply, SynchronizeWindowBackingStore,
};
use sugarplum_skylight_protocol::replies::NoReply;

use crate::Backings;
use crate::limits::{
    MAX_BACKING_BYTES_PER_CONNECTION, MAX_BACKING_BYTES_PER_WINDOW,
    MAX_BACKING_READS_PER_CONNECTION,
};
use crate::skylight::backing::helpers::{PAGE_SIZE, flushed_rows, object_size};
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, run};

pub(super) fn backing_call<B: Backings>(call: BackingCall, cx: &mut Cx<'_, B>) -> Option<Vec<u8>> {
    match call {
        BackingCall::Synchronize(request) => run(request, cx),
        BackingCall::Info(request) => run(request, cx),
        BackingCall::Port(request) => run(request, cx),
        BackingCall::Flush(request) => run(request, cx),
    }
}

/// The barrier: the client draws again once it has this reply. The relay copies the bytes of a read before it handles
/// the next message of the same socket, so every read sent ahead of the reply is done by then. Rows held back at the
/// read bound are therefore asked for now, unless the connection already has twice the bound outstanding, which no
/// client that waits for its flushes gets near.
impl Handler for SynchronizeWindowBackingStore {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = (cx.pid, self.wid);
        let memory = &mut cx.server.memory;
        if memory.outstanding(cx.client) < 2 * MAX_BACKING_READS_PER_CONNECTION
            && let Some(rows) = memory.take_deferred(cx.client, key)
        {
            cx.server.send_backing_read(cx.client, key, rows, cx.fx);
        }
        // Always 0, for a window that does not exist too.
        Ok(())
    }
}

/// The window's info page, made on first use. Only the owner gets it: the handle belongs to the owner's socket. Apple
/// has no such check.
impl Handler for GetWindowBackingInfo {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = (cx.pid, self.wid);
        let win = cx
            .server
            .owned_window(cx.client, key)
            .ok_or(ReturnCode::CG_FAILURE)?;
        let size = win.pixel_size();
        let backing = win.client_backing;
        let info = match backing.info {
            Some(info) => info,
            None => {
                let info = cx
                    .server
                    .new_memory(cx.client, PAGE_SIZE, MemoryAccess::ReadOnly, cx.fx)
                    .ok_or(ReturnCode::CG_FAILURE)?;
                cx.server
                    .write_generation(cx.client, info, backing.generation, cx.fx);
                info
            }
        };
        if let Some(win) = cx.server.windows.get_mut(key) {
            win.client_backing.info = Some(info);
            win.client_backing.size = size;
        }
        Ok(GetWindowBackingInfoReply { info })
    }
}

/// The window's pixels, made for its current pixel size on first use. Only the owner may write them.
impl Handler for GetWindowBackingPort {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = (cx.pid, self.wid);
        let win = cx
            .server
            .owned_window(cx.client, key)
            .ok_or(ReturnCode::CG_FAILURE)?;
        let size = win.pixel_size();
        let has_alpha = win.has_alpha();
        let existing = win.client_backing.pixels;
        if size.is_empty() {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "no backing for a window of no size"
            );
            return Err(ReturnCode::CG_FAILURE);
        }
        let (row_bytes, bytes) = object_size(size);
        let held: u64 = cx
            .server
            .windows
            .iter()
            .filter(|win| win.owner() == cx.client && win.wid() != self.wid)
            .map(|win| win.client_backing)
            .filter(|backing| backing.pixels.is_some())
            .map(|backing| object_size(backing.size).1)
            .sum();
        if bytes > MAX_BACKING_BYTES_PER_WINDOW as u64
            || held.saturating_add(bytes) > MAX_BACKING_BYTES_PER_CONNECTION as u64
        {
            peer_warn!(
                cx.server,
                cx.client,
                "backing limit",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.wid.0,
                bytes,
                held,
                "window backing refused: over a limit"
            );
            return Err(ReturnCode::CG_FAILURE);
        }
        let pixels = match existing {
            Some(pixels) => pixels,
            None => {
                // At most the per-window limit, so it fits.
                cx.server
                    .new_memory(cx.client, bytes as u32, MemoryAccess::ReadWrite, cx.fx)
                    .ok_or(ReturnCode::CG_FAILURE)?
            }
        };
        if let Some(win) = cx.server.windows.get_mut(key) {
            win.client_backing.pixels = Some(pixels);
            win.client_backing.size = size;
        }
        Ok(GetWindowBackingPortReply {
            pixels,
            size: bytes,
            row_bytes,
            has_alpha,
        })
    }
}

/// Read the rows the client drew. A window that is not the sender's, or has no pixels, or whose frames the readback
/// library publishes, is left alone. There is no reply port in any of the 58 recorded requests.
impl Handler for FlushRegion {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let key = (cx.pid, self.wid);
        let Some(win) = cx.server.owned_window(cx.client, key) else {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "flush of no window of the sender"
            );
            return Ok(NoReply);
        };
        let backing = win.client_backing;
        if backing.presented {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "flush ignored: the readback library presents this window"
            );
            return Ok(NoReply);
        }
        if backing.pixels.is_none() {
            tracing::debug!(
                pid = cx.pid.0,
                wid = self.wid.0,
                "flush of a window with no backing"
            );
            return Ok(NoReply);
        }
        let Some(rows) = flushed_rows(self.shape.as_ref(), win.resolution(), backing.size.height)
        else {
            return Ok(NoReply);
        };
        if cx.server.memory.outstanding(cx.client) >= MAX_BACKING_READS_PER_CONNECTION {
            cx.server.memory.defer(cx.client, key, rows);
        } else {
            cx.server.send_backing_read(cx.client, key, rows, cx.fx);
        }
        Ok(NoReply)
    }
}
