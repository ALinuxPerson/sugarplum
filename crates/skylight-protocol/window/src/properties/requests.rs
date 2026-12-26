//! The requests about a window's tags and properties.

mod helpers;

use sugarplum_models::{WindowId, WindowTags};
use sugarplum_skylight_protocol_base::body::{List, Name, OutOfLine};
use sugarplum_skylight_protocol_base::request;

use super::{GetWindowTagsReply, PropertyValue};

pub use helpers::*;

request! {
    /// `SetWindowListTags` (29247): set or clear tag bits of a list of windows.
    ///
    /// - **Request:** the number of windows, their ids, the tags as a 64-bit word (low, then high) and a flag, 0 to set
    ///   and 1 to clear. The stub takes 0 to `0x400` windows and a size of `0x30 + 4 * count`. No windows is a success
    ///   that changes nothing.
    /// - **Reply:** none.
    /// - **Samples:** 436, each of one window.
    ///
    /// The flag is understood from the recorded values: `0x40 0x2000` and similar with 0, and the same bits again with
    /// 1.
    #[derive(Eq)]
    SetWindowListTags = 29247 -> () {
        /// The windows.
        windows: Vec<WindowId> as List<MAX_LIST_WINDOWS>,
        /// The bits to change. Only the low 64 are sent.
        tags: WindowTags,
        /// Clear the bits instead of setting them.
        clear: bool,
    }
}

request! {
    /// `GetWindowTags` (29246): a window's tags.
    ///
    /// - **Reply:** [`GetWindowTagsReply`](super::GetWindowTagsReply).
    /// - **Samples:** 208. The low word is 0, 0x80000, 0x80001, 0x90000 or 0x90401.
    #[derive(Copy)]
    GetWindowTags = 29246 -> GetWindowTagsReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowProperty` (29248): set a named property of a window.
    ///
    /// - **Request:** complex, one out-of-line region: the window, the key as an inline string (a 4-byte offset that is
    ///   0, a length that counts the terminating NUL, the bytes padded to four) and the byte count of the value, which
    ///   is a binary plist of one object.
    /// - **Reply:** none.
    /// - **Samples:** 96, of `kCGSWindowTitle`, `SpacesUnmovable`, `CaptureOnlyEventRegion` and
    ///   `SetsCursorInBackground`.
    SetWindowProperty = 29248 -> () {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
        /// The value.
        value: PropertyValue as OutOfLine,
    }
}

request! {
    /// `DeleteWindowProperty` (29249): remove a property that [`SetWindowProperty`] set.
    ///
    /// - **Request:** simple: the window and the key, laid out as in [`SetWindowProperty`].
    /// - **Reply:** none.
    /// - **Samples:** 16, all of `kCGSActiveWindowLevel`.
    #[derive(Eq)]
    DeleteWindowProperty = 29249 -> () {
        /// The window.
        wid: WindowId,
        /// The key.
        key: String as Name,
    }
}
