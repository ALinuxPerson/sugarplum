use crate::WindowKey;

/// The shared memory apps draw their windows into, which the state machine
/// reads to pass clicks through transparent Dock pixels.
pub trait Backings {
    /// Map a window's pixels if they are not mapped yet. A failure is retried
    /// on the next frame.
    fn map(&mut self, key: WindowKey);
    /// Drop a mapping, once the window is resized or destroyed.
    fn unmap(&mut self, key: WindowKey);
    /// Drop a mapping because the window of a Mach connection is gone, and with it the buffer file the app's readback
    /// library wrote, which nothing else removes. The default only drops the mapping.
    ///
    /// Windows of the socket path never come here: SkyLight's overlay and the server both leave those files alone, and
    /// that stays so.
    fn discard(&mut self, key: WindowKey) {
        self.unmap(key);
    }
    /// A window's mapped pixels.
    fn pixels(&self, key: WindowKey) -> Option<&[u8]>;
}
