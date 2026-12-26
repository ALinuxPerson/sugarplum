//! The requests about the displays, and the enum that decodes them.

use sugarplum_models::{DisplayChangedSeed, DisplayId};
use sugarplum_skylight_protocol_base::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol_base::{calls, request};

use super::{AcceleratorForDisplayNumberReply, ServiceForDisplayNumberReply};
use crate::display_state::{DisplayStateSeed, DisplayUnit};

calls! {
    /// A decoded routine about the displays.
    DisplayCall -> DisplayReply {
        SystemState(GetDisplaySystemState),
        SeedValid(DisplayChangedSeedCheckValidity),
        RefreshTiming(DisplayGetRefreshTiming),
        PresetCount(DisplayGetPresetCount),
        ThermallyLimited(DisplayIsThermallyLimited),
        DisplayInfo(CopyDisplayInfoDictionary),
        Accelerator(AcceleratorForDisplayNumber),
        DisplayService(ServiceForDisplayNumber),
    }
}

request! {
    /// `DisplayChangedSeedCheckValidity` (29672): whether a display-changed seed is still current.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 52, all with seed 4. The reply is true in all.
    #[derive(Copy)]
    DisplayChangedSeedCheckValidity = 29672 -> bool {
        /// The seed to check.
        seed: DisplayChangedSeed,
    }
}

request! {
    /// `DisplayGetRefreshTiming` (30023): the display's refresh timing.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of four words.
    /// - **Samples:** 1235, always right after `GetRealtimeDisplayDataShmemPort` and with the same word. The reply is
    ///   `0 0 0x01fca055 0` in all.
    ///
    /// The reply is a recorded constant, probably a refresh interval in nanoseconds (33.33 ms, 30 Hz, on the reference
    /// VM, which has no GPU).
    #[derive(Copy)]
    DisplayGetRefreshTiming = 30023 -> WordsReply<Self, 4> {
        /// The display.
        display: DisplayId,
    }
}

request! {
    /// `DisplayGetPresetCount` (29709): how many presets, such as reference modes, a display has.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the number.
    /// - **Samples:** 1 in `goal27-mig-status-items`, answered 0.
    #[derive(Copy, Eq)]
    DisplayGetPresetCount = 29709 -> WordsReply<Self, 1> {
        /// The display.
        display: DisplayId,
    }
}

request! {
    /// `DisplayIsThermallyLimited` (29719): whether a display is dimmed because it is too hot.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 1 in `goal27-mig-status-items`, answered false.
    ///
    /// The meaning is from the name.
    #[derive(Copy, Eq)]
    DisplayIsThermallyLimited = 29719 -> bool {
        /// The display.
        display: DisplayId,
    }
}

request! {
    /// `CopyDisplayInfoDictionary` (30027): what a display is.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a property list
    ///   ([`display_info_dictionary`](super::display_info_dictionary)), whose count is its length in bytes.
    /// - **Samples:** 1 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    CopyDisplayInfoDictionary = 30027 -> ArrayReply<Self> {
        /// The display.
        display: DisplayId,
    }
}

request! {
    /// `AcceleratorForDisplayNumber` (32005): the graphics accelerator behind one unit of a display, asked once for
    /// each unit.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`AcceleratorForDisplayNumberReply`](super::AcceleratorForDisplayNumberReply), or status 1007 for a display with no device and
    ///   1001 for a unit the device does not have.
    /// - **Samples:** 40.
    #[derive(Copy, Eq)]
    AcceleratorForDisplayNumber = 32005 -> AcceleratorForDisplayNumberReply {
        /// The display: the main one, `0x5b81c5c0`, and four others, `0x3f003d` to `0x3f0040`, in the samples.
        display: DisplayId,
        /// The unit, which Apple calls the display's device alias: 0 for the main display and 1 to 4 for the others.
        unit: DisplayUnit,
    }
}

request! {
    /// `ServiceForDisplayNumber` (32004): the IOKit service of one unit of a display.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`ServiceForDisplayNumberReply`](super::ServiceForDisplayNumberReply), or the statuses of
    ///   [`AcceleratorForDisplayNumber`].
    /// - **Samples:** 1 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    ServiceForDisplayNumber = 32004 -> ServiceForDisplayNumberReply {
        /// The display.
        display: DisplayId,
        /// The unit, 0 in the sample.
        unit: DisplayUnit,
    }
}

request! {
    /// `GetDisplaySystemState` (32003): the display system's state.
    ///
    /// - **Request:** session port, simple, 40 bytes: NDR and the 64-bit seed of the state the client has cached.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a
    ///   [`DisplaySystemState`](crate::display_state::DisplaySystemState), or an empty one that means "unchanged".
    /// - **Samples:** 2473. The 43 with seed 0 got 2534 bytes (the serialized state, identical in the 23 whose region
    ///   the dump kept). The other 2430, with seed 8, got address 0, size 0 and count 0.
    ///
    /// SkyLight's `get_current_display_system_state` sends `cached->seed`, which is 0 when it has none; it is the value
    /// at wire offset 4 of the state it decoded.
    ///
    /// The client's decode: a reply whose region is empty returns its cached state, which is NULL when it has none, so
    /// with an empty answer it asks again on every use.
    #[derive(Copy, Eq)]
    GetDisplaySystemState = 32003 -> ArrayReply<Self> {
        /// The client's cached seed: 0 in 43 requests and 8 in 2430.
        seed: DisplayStateSeed,
    }
}
