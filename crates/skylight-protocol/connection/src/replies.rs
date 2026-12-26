//! The replies to the connection-level requests.

mod base;
mod impls;

use sugarplum_models::{
    ColorSpaceId, KeyFocusId, ProcessSerialNumber, StructuralRegionId, SymbolicHotKey, WindowId,
};
use sugarplum_skylight_protocol_base::reply;

use super::requests::{
    AcceleratorForDisplayNumber, DequeueHideOrShowServiceReq, GetKeyFocusProcess,
    GetRealtimeDisplayDataShmemPort, GetSymbolicHotKeyValue, RegisterColorSpace,
    RegisterCursorImages, ReserveStructuralRegionIDRange, ServiceForDisplayNumber,
    StealKeyFocusReturningID,
};
use super::{AcceleratorId, CursorSeed, HotKeyRepresentation, KeyEquivalent, ServiceRequestId};

pub use base::*;

/// The reply to [`GetSymbolicHotKeyRepresentation`](super::GetSymbolicHotKeyRepresentation): what the hot key is
/// pressed with.
///
/// - **Layout:** 88 bytes: a status of 0 and a 52-byte structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

reply! {
    /// The reply to [`GetSymbolicHotKeyValue`](super::GetSymbolicHotKeyValue): the key the hot key is pressed with.
    ///
    /// - **Layout:** 48 bytes: a status of 0 and the key.
    GetSymbolicHotKeyValueReply for GetSymbolicHotKeyValue, 48 bytes
    status body {
        /// The key.
        key: KeyEquivalent,
    }
}

/// The reply to [`GetCursorScale`](super::GetCursorScale): the size of the cursor.
///
/// - **Layout:** 40 bytes: a status of 0 and the scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GetCursorScaleReply {
    /// The size of the cursor, where 1 is normal: 1 in the sample.
    pub scale: f32,
}

reply! {
    /// The reply to [`RegisterCursorImages`](super::RegisterCursorImages): the seed of the session's cursor.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the seed.
    RegisterCursorImagesReply for RegisterCursorImages, 40 bytes
    status body {
        /// The seed of the session's cursor, now that it is this one: 14, 16 and 18 in the samples. The stub writes none for
        /// a cursor that is not made current.
        seed: CursorSeed,
    }
}

reply! {
    /// The reply to [`StealKeyFocusReturningID`](super::StealKeyFocusReturningID): what to release the keys with.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the id.
    StealKeyFocusReturningIDReply for StealKeyFocusReturningID, 40 bytes
    status body {
        /// The id: 101 for a session's first, and one more for each after that.
        id: KeyFocusId,
    }
}

/// What [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates) answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}

/// The reply to [`GetSymbolicHotKeyValuesAndStates`](super::GetSymbolicHotKeyValuesAndStates): the key and state of
/// each hot key.
///
/// - **Layout:** 52 bytes and 16 for each hot key: a status of 0 and four counted arrays, the characters, the key
///   codes, the modifiers and the states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValuesAndStatesReply {
    /// The hot keys asked about, in the order of the request.
    pub hot_keys: Vec<HotKeyState>,
}

/// The reply to [`GetWindowListWithTags`](super::GetWindowListWithTags): the windows that match.
///
/// - **Layout:** 44 bytes and 4 for each window: a status that is always 0, the number of windows, their ids inline and
///   the number again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}

reply! {
    /// The reply to [`ServiceForDisplayNumber`]: that there is no service.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`), null here, and no body.
    ServiceForDisplayNumberReply for ServiceForDisplayNumber, 40 bytes
    fixed ports { NULL: CopySend }
}

reply! {
    /// The reply to [`GetKeyFocusProcess`](super::GetKeyFocusProcess): the process that has the keyboard.
    ///
    /// - **Layout:** 48 bytes: a status of 0, the process serial number (high, low) and a one-byte boolean flag.
    /// - **Samples:** 45. The flag is 1 in 41 and 0 in 4.
    GetKeyFocusProcessReply for GetKeyFocusProcess, 48 bytes
    status body {
        /// The process, or 0 for none.
        psn: ProcessSerialNumber,
        /// The flag: whether there is such a process.
        has_focus: bool,
    }
}

reply! {
    /// The reply to [`GetRealtimeDisplayDataShmemPort`](super::GetRealtimeDisplayDataShmemPort): a port to the page.
    ///
    /// - **Layout:** 40 bytes, complex: one port (`COPY_SEND`) and no body.
    GetRealtimeDisplayDataShmemPortReply for GetRealtimeDisplayDataShmemPort, 40 bytes
    ports {
        /// The memory object of the page.
        page: CopySend,
    }
}

reply! {
    /// The reply to [`AcceleratorForDisplayNumber`](super::AcceleratorForDisplayNumber): that there is no accelerator.
    ///
    /// - **Layout:** 52 bytes, complex: one null port (`COPY_SEND`), then the accelerator's id. There is no status.
    AcceleratorForDisplayNumberReply for AcceleratorForDisplayNumber, 52 bytes
    fixed ports { NULL: CopySend }
    body {
        /// The accelerator's own number, not the request's unit: for a framebuffer without a GPU both come from one counter,
        /// so they are equal in every sample.
        id: AcceleratorId,
    }
}

reply! {
    /// The reply to [`RegisterColorSpace`](super::RegisterColorSpace): the color space's name.
    ///
    /// - **Layout:** 40 bytes: a status of 0 and the identifier.
    RegisterColorSpaceReply for RegisterColorSpace, 40 bytes
    status body {
        /// The identifier, which `CopyColorSpace` then takes from any client.
        id: ColorSpaceId,
    }
}

reply! {
    /// The reply to [`DequeueHideOrShowServiceReq`](super::DequeueHideOrShowServiceReq): the request.
    ///
    /// - **Layout:** 52 bytes: a status of 0, the operation, the request's id and the process serial number (high, low).
    ///
    /// Our server answers zeros when no request waits.
    DequeueHideOrShowServiceReqReply for DequeueHideOrShowServiceReq, 52 bytes
    status body {
        /// The operation: 2 to hide and 3 to show.
        op: u32,
        /// The id to complete the request by.
        id: ServiceRequestId,
        /// The process that is to show or hide.
        psn: ProcessSerialNumber,
    }
}

reply! {
    /// The reply to [`ReserveStructuralRegionIDRange`](super::ReserveStructuralRegionIDRange): the range.
    ///
    /// - **Layout:** 44 bytes: a status of 0 and the first id as a `u64`, low word first.
    /// - **Samples:** 1 decoded, where the id is `0xfb3`.
    ReserveStructuralRegionIDRangeReply for ReserveStructuralRegionIDRange, 44 bytes
    status body {
        /// The first id of the range. The others follow it.
        first: StructuralRegionId,
    }
}
