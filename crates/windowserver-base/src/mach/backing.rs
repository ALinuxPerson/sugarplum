//! The backing of a window of Apple's client: the memory the client maps and draws into, what it says it drew
//! (`FlushRegion`), and the frame the server makes of that.
//!
//! The server has the relay make two objects for a window on its owner's connection, only when asked: an info page whose
//! first word is a generation, mapped read-only, and the pixels, mapped read-write. The client compares the generation on
//! every lock of the backing and asks for the pixels again when it changed, which is how a resize reaches it. A flush is
//! answered by reading the flushed rows out of the pixel object; they are kept in the window's [`Backings`] and published
//! as a frame, as one that a presenter sends is.

use std::ops::Range;

use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{
    ConnectionId, MemoryAccess, Pid, PixelScale, PixelSize, PortHandle, ReturnCode, Seq, Stride,
    WindowId, WindowLocal,
};
use sugarplum_skylight_protocol::backing::{
    BackingCall, FlushRegion, GetWindowBackingInfoReply, GetWindowBackingPortReply,
    SynchronizeWindowBackingStore,
};
use sugarplum_skylight_protocol::formats::region::Region;
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::done;

use crate::mach::limits::{
    MAX_BACKING_BYTES_PER_CONNECTION, MAX_BACKING_BYTES_PER_WINDOW,
    MAX_BACKING_READS_PER_CONNECTION,
};
use crate::mach::memory::BackingRead;
use crate::mach::request::{Answer, Outcome};
use crate::mach::{MachWindowServer, Outgoing};
use crate::{Backings, Window, WindowKey};

/// The size of an info page, and the unit a pixel object's size is rounded up to.
const PAGE_SIZE: u32 = 0x1000;

/// Which pixel size of a window's backing something is about: the first word of the info page, which the client compares with
/// the one it cached. Not the `generation` of a [`Window`], which its readback library counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct BackingGeneration(u32);

impl BackingGeneration {
    /// The first one: not 0, so that it differs from a client that has cached nothing.
    const FIRST: Self = Self(1);

    /// The one after this.
    const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// The word on the info page.
    const fn to_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

/// What a window of Apple's client has for its backing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClientBacking {
    /// The info page, once asked for.
    info: Option<PortHandle>,
    /// The pixel object, once asked for and until the pixel size changes. It always fits `size`.
    pixels: Option<PortHandle>,
    /// The pixel size `generation` is about, kept while either object was asked for.
    size: PixelSize,
    /// Changes whenever the pixel size does.
    generation: BackingGeneration,
    /// The process's readback library published a frame of this window, which wins over what the client flushes.
    presented: bool,
}

impl Default for ClientBacking {
    fn default() -> Self {
        Self {
            info: None,
            pixels: None,
            size: PixelSize::default(),
            generation: BackingGeneration::FIRST,
            presented: false,
        }
    }
}

pub(super) const fn outcome(call: &BackingCall) -> Outcome {
    match call {
        BackingCall::Synchronize(_)
        | BackingCall::Info(_)
        | BackingCall::Port(_)
        | BackingCall::Flush(_) => Outcome::Answered,
    }
}

/// Bytes per row of a pixel object for `size`, and the object's size: whole pages.
fn object_size(size: PixelSize) -> (Stride, u64) {
    let row = Stride::packed(size.width);
    let bytes = (u64::from(row.0) * u64::from(size.height)).next_multiple_of(u64::from(PAGE_SIZE));
    (row, bytes)
}

/// The rows of a `height`-row backing that a flushed region covers, or `None` if none. The region is in window
/// coordinates and whether the client has already scaled it by `scale` is not known, so the rows cover both readings:
/// reading too much is harmless.
fn flushed_rows(
    shape: Option<&Region<WindowLocal>>,
    scale: PixelScale,
    height: u32,
) -> Option<Range<u32>> {
    let Some(shape) = shape else {
        return (height > 0).then_some(0..height);
    };
    let bounds = shape.bounds()?;
    let scale = scale.get();
    let (top, bottom) = (f64::from(bounds.min.y), f64::from(bounds.max.y));
    let clip = |row: f64| row.clamp(0.0, f64::from(height)) as u32;
    let rows = clip(top.min(top * scale).floor())..clip(bottom.max(bottom * scale).ceil());
    (!rows.is_empty()).then_some(rows)
}

impl<B: Backings> MachWindowServer<B> {
    pub(super) fn backing_call(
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

    /// The window `key`, if the connection `client` owns it.
    fn owned_window(&self, client: ConnectionId, key: WindowKey) -> Option<&Window> {
        self.server.window(key).filter(|win| win.owner() == client)
    }

    /// What a window has for its backing: nothing, if its client never asked.
    fn client_backing(&self, key: WindowKey) -> ClientBacking {
        self.windows
            .get(&key)
            .map_or_else(ClientBacking::default, |state| state.backing)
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
        let backing = self.client_backing((pid, wid));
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
        if let Some(state) = self.window_state((pid, wid)) {
            state.backing.info = Some(info);
            state.backing.size = size;
        }
        Ok(Some(ReplyMessage::encode(&GetWindowBackingInfoReply {
            info,
        })))
    }

    /// Write the generation to `info`, a window's info page on `owner`'s socket.
    fn write_generation(
        &self,
        owner: ConnectionId,
        info: PortHandle,
        generation: BackingGeneration,
        fx: &mut Outgoing,
    ) {
        #[expect(
            clippy::disallowed_methods,
            reason = "CORRECTNESS: the generation is the first word of an info page, `to_bytes` gives that word, and both callers pass a window's info page"
        )]
        self.memory_write_unvalidated(owner, info, 0, &generation.to_bytes(), fx);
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
        let existing = self.client_backing((pid, wid)).pixels;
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
            .filter(|&(&other, state)| {
                state.owner == client && other != (pid, wid) && state.backing.pixels.is_some()
            })
            .map(|(_, state)| object_size(state.backing.size).1)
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
        if let Some(state) = self.window_state((pid, wid)) {
            state.backing.pixels = Some(pixels);
            state.backing.size = size;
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
        let backing = self.client_backing((pid, wid));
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

    /// Ask the relay for `rows` of a window's pixel object.
    fn send_backing_read(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        rows: Range<u32>,
        fx: &mut Outgoing,
    ) {
        let backing = self.client_backing(key);
        let Some(pixels) = backing.pixels else {
            return;
        };
        let row = Stride::packed(backing.size.width).0;
        let generation = backing.generation;
        // Both fit: the whole object is at most the per-window limit.
        let (offset, len) = (rows.start * row, (rows.end - rows.start) * row);
        let read = BackingRead {
            key,
            generation,
            rows,
        };
        self.memory_read(client, pixels, offset, len, read, fx);
    }

    /// The relay's answer to a read: the bytes, or `None` if it could not read them.
    pub(crate) fn memory_data(
        &mut self,
        client: ConnectionId,
        token: Seq,
        bytes: Option<&[u8]>,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        let Some(read) = self.memory.answered(client, token) else {
            peer_warn!(
                self,
                client,
                "memory data for no read",
                cid = client.0,
                token = token.0,
                "memory data for no read"
            );
            return fx;
        };
        // A place is free: the rows that have waited longest are asked for.
        while self.memory.outstanding(client) < MAX_BACKING_READS_PER_CONNECTION {
            let Some((key, rows)) = self.memory.next_deferred(client) else {
                break;
            };
            self.send_backing_read(client, key, rows, &mut fx);
        }
        self.publish_rows(client, read, bytes, &mut fx);
        fx
    }

    /// Keep the rows read from a window's pixel object and publish the window's frame, unless the window or its pixel size
    /// has changed since the read was asked for.
    fn publish_rows(
        &mut self,
        client: ConnectionId,
        read: BackingRead,
        bytes: Option<&[u8]>,
        fx: &mut Outgoing,
    ) {
        let BackingRead {
            key,
            generation,
            rows,
        } = read;
        let (pid, wid) = key;
        let Some(bytes) = bytes else {
            peer_warn!(
                self,
                client,
                "backing read failed",
                pid = pid.0,
                wid = wid.0,
                "the relay could not read a window's backing"
            );
            return;
        };
        let backing = self.client_backing(key);
        if self.server.window(key).is_none()
            || backing.generation != generation
            || backing.presented
        {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "backing rows for a window that changed since dropped"
            );
            return;
        }
        let size = backing.size;
        let stride = Stride::packed(size.width);
        if bytes.len() != (rows.end - rows.start) as usize * stride.bytes() {
            peer_warn!(
                self,
                client,
                "backing read size",
                pid = pid.0,
                wid = wid.0,
                len = bytes.len(),
                "a backing read came back with the wrong size"
            );
            return;
        }
        fx.redraw |= self.server.store_frame(key, size, rows.start, bytes);
        // The harness reads this line. The pixels are premultiplied BGRA: byte 3 is alpha.
        tracing::debug!(
            pid = pid.0,
            wid = wid.0,
            ?size,
            ?rows,
            opaque_pixels = bytes
                .as_chunks::<{ BYTES_PER_PIXEL as usize }>()
                .0
                .iter()
                .filter(|pixel| pixel[3] != 0)
                .count(),
            "mach backing frame"
        );
    }

    /// After a change of a window's pixel size to `size`: if its client asked for a backing, bump the generation on the info page and drop the pixel object, so the client asks for a new one.
    pub(crate) fn client_backing_resized(
        &mut self,
        key: WindowKey,
        size: PixelSize,
        fx: &mut Outgoing,
    ) {
        let Some(state) = self.windows.get_mut(&key) else {
            return;
        };
        let owner = state.owner;
        let backing = &mut state.backing;
        if (backing.info.is_none() && backing.pixels.is_none()) || size == backing.size {
            return;
        }
        backing.size = size;
        backing.generation = backing.generation.next();
        let (generation, info, pixels) = (backing.generation, backing.info, backing.pixels.take());
        if let Some(info) = info {
            self.write_generation(owner, info, generation, fx);
        }
        if let Some(pixels) = pixels {
            self.memory_destroy(owner, pixels, fx);
        }
        let _ = self.memory.take_deferred(owner, key);
    }

    /// The readback library published a frame of a window: what its client flushes no longer counts.
    pub(crate) fn client_backing_presented(&mut self, key: WindowKey) {
        let Some(state) = self.window_state(key) else {
            return;
        };
        state.backing.presented = true;
        let owner = state.owner;
        let _ = self.memory.take_deferred(owner, key);
    }

    /// The process's readback library is gone: its windows' flushes count again.
    pub(crate) fn client_backing_presenter_left(&mut self, pid: Pid) {
        for (_, state) in self.windows.iter_mut().filter(|(key, _)| key.0 == pid) {
            state.backing.presented = false;
        }
    }

    /// Drop the objects of a window that has been released. (Those of a connection that closed go with its socket.)
    pub(crate) fn release_client_backing(
        &mut self,
        key: WindowKey,
        owner: ConnectionId,
        backing: &ClientBacking,
        fx: &mut Outgoing,
    ) {
        for object in [backing.info, backing.pixels].into_iter().flatten() {
            self.memory_destroy(owner, object, fx);
        }
        let _ = self.memory.take_deferred(owner, key);
    }
}

#[cfg(test)]
mod tests {
    use euclid::{Box2D, point2};

    use super::*;

    fn region(top: i32, bottom: i32) -> Region<WindowLocal> {
        Region::from_box(Box2D::new(point2(0, top), point2(10, bottom)))
    }

    #[test]
    fn flushed_rows_cover_a_region_scaled_or_not_and_stay_inside_the_backing() {
        assert_eq!(flushed_rows(None, PixelScale::new(1.0), 24), Some(0..24));
        assert_eq!(flushed_rows(None, PixelScale::new(1.0), 0), None);
        assert_eq!(
            flushed_rows(Some(&region(4, 8)), PixelScale::new(1.0), 24),
            Some(4..8)
        );
        // Scaled by 2 the rows are 8..16, unscaled 4..8: both.
        assert_eq!(
            flushed_rows(Some(&region(4, 8)), PixelScale::new(2.0), 48),
            Some(4..16)
        );
        // Rounded outwards.
        assert_eq!(
            flushed_rows(Some(&region(3, 5)), PixelScale::new(1.5), 48),
            Some(3..8)
        );
        assert_eq!(
            flushed_rows(Some(&region(-8, 100)), PixelScale::new(1.0), 24),
            Some(0..24)
        );
        assert_eq!(
            flushed_rows(Some(&region(30, 40)), PixelScale::new(1.0), 24),
            None
        );
        assert_eq!(
            flushed_rows(
                Some(&Region::decode(&region(0, 0).encode()).unwrap()),
                PixelScale::new(1.0),
                24
            ),
            None
        );
    }

    #[test]
    fn a_pixel_object_is_whole_pages_of_packed_rows() {
        assert_eq!(
            object_size(PixelSize::new(1280, 24)),
            (Stride(0x1400), 0x1_e000)
        );
        assert_eq!(object_size(PixelSize::new(10, 3)), (Stride(40), 0x1000));
    }
}
