//! What the server keeps about the memory that a client draws a window into.

use sugarplum_models::{PixelSize, PortHandle};

/// Which pixel size of a window's backing something is about: the first word of the info page, which the client compares with
/// the one it cached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackingGeneration(u32);

impl BackingGeneration {
    /// The first one: not 0, so that it differs from a client that has cached nothing.
    const FIRST: Self = Self(1);

    /// The one after this.
    pub const fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }

    /// The word on the info page.
    pub const fn to_bytes(self) -> [u8; 4] {
        self.0.to_le_bytes()
    }
}

/// The memory that a client draws a window into.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ClientBacking {
    /// The info page, once asked for.
    pub info: Option<PortHandle>,
    /// The pixel object, once asked for and until the pixel size changes. It always fits `size`.
    pub pixels: Option<PortHandle>,
    /// The pixel size `generation` is about, kept while either object was asked for.
    pub size: PixelSize,
    /// Changes whenever the pixel size does.
    pub generation: BackingGeneration,
    /// The process's readback library published a frame of this window, which wins over what the client flushes.
    pub presented: bool,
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
