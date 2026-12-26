//! The routines of a window's surfaces: layers of a window that each show something of its own, such as what CoreAnimation
//! draws in a context. Dock draws all of its windows this way.
//!
//! Layouts are from the disassembly of the server stubs in SkyLight 20G1443 and agree with the Big Sur recording
//! `goal27-mig-dock`, in which Dock restarts twice: the sample counts are from there. No recording has [`RemoveSurface`],
//! [`RemoveAllSurfaces`] or [`SetSurfaceResolution`].

#![forbid(unsafe_code)]

mod replies;
mod requests;

use sugarplum_models::{ContextId, DisplayId, WindowId};

pub use replies::*;
pub use requests::*;

/// What a surface shows: a kind and an id, whose type the kind decides. The names are ours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceContent {
    /// Kind 1: another window.
    Window(WindowId),
    /// Kind 2: a display.
    Display(DisplayId),
    /// Kind 4: a `CAContext`, the only one in the samples.
    LayerContext(ContextId),
    /// Any other kind, with the id as sent: [`NOTHING`](Self::NOTHING), [`REFUSED`](Self::REFUSED), or one that the server
    /// takes and that changes nothing.
    Other {
        /// The kind.
        kind: u32,
        /// The id, which means nothing.
        id: u32,
    },
}

impl SurfaceContent {
    /// The kind of no content, which ends a binding.
    pub const NOTHING: u32 = 0;
    /// The kind that the server refuses with status 1001.
    pub const REFUSED: u32 = 3;

    const WINDOW: u32 = 1;
    const DISPLAY: u32 = 2;
    const LAYER_CONTEXT: u32 = 4;

    /// The content of a kind and an id.
    const fn from_words(kind: u32, id: u32) -> Self {
        match kind {
            Self::WINDOW => Self::Window(WindowId(id)),
            Self::DISPLAY => Self::Display(DisplayId(id)),
            Self::LAYER_CONTEXT => Self::LayerContext(ContextId(id)),
            _ => Self::Other { kind, id },
        }
    }

    /// Its kind and its id.
    const fn words(self) -> (u32, u32) {
        match self {
            Self::Window(wid) => (Self::WINDOW, wid.0),
            Self::Display(display) => (Self::DISPLAY, display.0),
            Self::LayerContext(context) => (Self::LAYER_CONTEXT, context.0),
            Self::Other { kind, id } => (kind, id),
        }
    }
}

#[cfg(test)]
mod tests;
