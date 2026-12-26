//! What the backing routines use to answer, and what happens to a backing when no routine is being answered: the relay sends
//! the pixels it read, the window gets a new size, or the readback library presents it.

use std::ops::Range;

use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{
    ConnectionId, Pid, PixelScale, PixelSize, PortHandle, Seq, Stride, WindowLocal,
};
use sugarplum_skylight_protocol::backing::BackingCall;
use sugarplum_skylight_protocol::formats::region::Region;

use crate::limits::MAX_BACKING_READS_PER_CONNECTION;
use crate::memory::BackingRead;
use crate::skylight::helpers::Outcome;
use crate::window::BackingGeneration;
use crate::{Backings, Outgoing, Window, WindowKey, WindowServer};

/// The size of an info page, and the unit a pixel object's size is rounded up to.
pub(super) const PAGE_SIZE: u32 = 0x1000;

impl<B: Backings> WindowServer<B> {
    /// The window `key`, if the connection `client` owns it.
    pub(super) fn owned_window(&self, client: ConnectionId, key: WindowKey) -> Option<&Window> {
        self.window(key).filter(|win| win.owner() == client)
    }

    /// Write the generation to `info`, a window's info page on `owner`'s socket.
    pub(super) fn write_generation(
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

    /// Ask the relay for `rows` of a window's pixel object.
    pub(super) fn send_backing_read(
        &mut self,
        client: ConnectionId,
        key: WindowKey,
        rows: Range<u32>,
        fx: &mut Outgoing,
    ) {
        let Some(backing) = self.window(key).map(|win| win.client_backing) else {
            return;
        };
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
        let backing = self.window(key).map(|win| win.client_backing);
        let Some(backing) =
            backing.filter(|backing| backing.generation == generation && !backing.presented)
        else {
            tracing::debug!(
                pid = pid.0,
                wid = wid.0,
                "backing rows for a window that changed since dropped"
            );
            return;
        };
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
        fx.redraw |= self.store_frame(key, size, rows.start, bytes);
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
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        let owner = win.owner();
        let backing = &mut win.client_backing;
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
        let Some(win) = self.windows.get_mut(key) else {
            return;
        };
        win.client_backing.presented = true;
        let owner = win.owner();
        let _ = self.memory.take_deferred(owner, key);
    }

    /// The process's readback library is gone: its windows' flushes count again.
    pub(crate) fn client_backing_presenter_left(&mut self, pid: Pid) {
        for win in self.windows.iter_mut().filter(|win| win.pid() == pid) {
            win.client_backing.presented = false;
        }
    }
}

pub(in crate::skylight) const fn outcome(call: &BackingCall) -> Outcome {
    match call {
        BackingCall::Synchronize(_)
        | BackingCall::Info(_)
        | BackingCall::Port(_)
        | BackingCall::Flush(_) => Outcome::Answered,
    }
}

/// Bytes per row of a pixel object for `size`, and the object's size: whole pages.
pub(super) fn object_size(size: PixelSize) -> (Stride, u64) {
    let row = Stride::packed(size.width);
    let bytes = (u64::from(row.0) * u64::from(size.height)).next_multiple_of(u64::from(PAGE_SIZE));
    (row, bytes)
}

/// The rows of a `height`-row backing that a flushed region covers, or `None` if none. The region is in window
/// coordinates and whether the client has already scaled it by `scale` is not known, so the rows cover both readings:
/// reading too much is harmless.
pub(super) fn flushed_rows(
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
