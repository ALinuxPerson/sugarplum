//! The replies to the requests about making and releasing windows.

mod helpers;

use sugarplum_models::{ColorSpaceId, ConnectionId, WindowId};
use sugarplum_skylight_protocol_base::reply;

use super::CreateWindow;

pub use helpers::*;

reply! {
    /// The reply to [`CreateWindow`](super::CreateWindow): the new window and a memory entry with its state.
    ///
    /// - **Layout:** 68 bytes, complex: a send right to the memory entry, then the window id, the owner's connection
    ///   id, a word that is not understood, a word that comes from the window (probably its resolution as an integer)
    ///   and the color space identifier.
    /// - **Samples:** 80. The word that is not understood is `0x30007`, and the one after it 1, in all. The color space
    ///   is `0xdf7d28d9`, the same number `GetWindowColorProfile` answers.
    ///
    /// The memory entry is 0x28 bytes of the window's state, made with `mach_make_memory_entry_64`; what is in it is
    /// not known.
    CreateWindowReply for CreateWindow, 68 bytes
    ports {
        /// The memory entry the relay makes, as the relay's handle.
        state: MoveSend,
    }
    body {
        /// The new window.
        wid: WindowId,
        /// The connection that owns it.
        connection: ConnectionId,
        /// Not understood: `0x30007`.
        unknown: u32,
        /// Recorded constant 1.
        one: u32,
        /// The color space identifier.
        color_space: ColorSpaceId,
    }
}
