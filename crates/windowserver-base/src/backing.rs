use crate::WindowKey;

/// The shared memory apps draw their windows into, which the state machine
/// reads to pass clicks through transparent Dock pixels.
pub trait Backings {
    /// Map a window's pixels if they are not mapped yet. A failure is retried
    /// on the next frame.
    fn map(&mut self, key: WindowKey);
    /// Drop a mapping, once the window is resized or destroyed.
    fn unmap(&mut self, key: WindowKey);
    /// A window's mapped pixels.
    fn pixels(&self, key: WindowKey) -> Option<&[u8]>;
}
