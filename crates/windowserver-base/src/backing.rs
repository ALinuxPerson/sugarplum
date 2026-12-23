use sugarplum_models::PixelSize;

use crate::WindowKey;

/// The shared memory apps draw their windows into, which the state machine
/// reads to pass clicks through transparent Dock pixels.
pub trait Backings {
    /// Map a window's pixels if they are not mapped yet, in place of rows [`Backings::store`] kept. A failure is retried
    /// on the next frame.
    fn map(&mut self, key: WindowKey);
    /// Drop a mapping, once the window is resized or destroyed.
    fn unmap(&mut self, key: WindowKey);
    /// Drop a mapping because its window is gone, and with it the window's buffer file, which is the server's to remove
    /// ([`BufferOwner::Server`](crate::BufferOwner::Server)). The default only drops the mapping.
    ///
    /// Windows of clients that own their files never come here: SkyLight's overlay and the server both leave those files
    /// alone, and that stays so.
    fn discard(&mut self, key: WindowKey) {
        self.unmap(key);
    }
    /// Keep whole rows of a window's `size` pixels (premultiplied BGRA, `size.width * 4` bytes a row) that the server read
    /// out of a client's own memory, starting at row `first_row`. The rows are kept in a buffer of the server's own, in
    /// place of a mapping the window has, and are what [`Backings::pixels`] then returns. Rows never stored are
    /// transparent.
    fn store(&mut self, key: WindowKey, size: PixelSize, first_row: u32, rows: &[u8]);
    /// A window's mapped pixels.
    fn pixels(&self, key: WindowKey) -> Option<&[u8]>;
}
