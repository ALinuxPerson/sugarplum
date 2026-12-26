//! The requests about making and releasing windows.

mod impls;

use sugarplum_models::{BackingType, WindowId, WindowTags};
use sugarplum_skylight_protocol_base::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol_base::request;

request! {
    /// `TerminateWindow` (29205): release a window.
    ///
    /// - **Client:** `SLSReleaseWindow`.
    /// - **Reply:** none. The status is 0 for a window that does not exist or that the sender may not release, and
    ///   nothing happens then.
    /// - **Samples:** 24.
    #[derive(Copy, Eq)]
    TerminateWindow = 29205 -> () {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowIsOneShot` (29256): make a window a one-shot window, which is released after its first order out.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8. The flag was 1 in the 2 that were decoded.
    ///
    /// The meaning is from the name; nothing records its effect.
    #[derive(Copy)]
    SetWindowIsOneShot = 29256 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it is a one-shot window.
        one_shot: bool,
    }
}

/// `CreateWindow` (29463): make a window.
///
/// - **Request:** complex, one out-of-line region: the backing type (the stub accepts 2, 3 and 5), the region's byte
///   count, a flags word that the stub masks into WSWindowCreate's flags (not understood), a 64-bit tag word and a word
///   that goes to `WSCALayerBackingInitialize`. The region is the window's initial shape.
/// - **Reply:** [`CreateWindowReply`](super::CreateWindowReply), or status 1000 for a zero-size region (a null address)
///   or bytes that are no region, 1001 for a backing type other than 2, 3 and 5, and `MIG_TYPE_ERROR` for a descriptor
///   that is not an out-of-line region of the body's count; `meta/tests/stub_errors.rs` has each.
/// - **Samples:** 80. The backing type is 2 in 48 and 5 in 32, the flags are `0x20d` in 8, `0x94` in 40 and 0 in 32,
///   and the tags and the last word are 0 in all.
///
/// The first of an app's windows is among its first calls.
///
/// The dump kept the region's bytes in 60 samples: with flags `0x94` a 1280x24 rectangle (30 of 40: menu bar windows at
/// their real size), with `0x20d` a 1x1 one (6 of 8) and with 0 the 12-byte encoded empty region (24 of 32). A later
/// `ShapeWindow` sets the real frame of the last two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateWindow {
    /// The backing type.
    pub backing: BackingType,
    /// The initial shape: empty, 1x1 or 1280x24, at 0 0 in every sample, which does not say what its coordinates are relative
    /// to.
    pub shape: Region<Unestablished>,
    /// Not understood: `0x20d`, `0x94` or 0.
    pub flags: u32,
    /// The initial tags, none in 80 of 80. Only the low 64 are sent.
    pub tags: WindowTags,
    /// Not understood, 0 in 80 of 80.
    pub extra: u32,
}
