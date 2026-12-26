//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes, color spaces and the display seed.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Each type says what is understood and what is a recorded constant, with
//! the number of samples. A request that the recordings show without a reply port (header bits `0x1100`) gets no
//! reply from the server whatever this crate could build: the relay passes a zero token.
//!
//! [`event_stream`] is the format of what `GetPortStreamOutofline` returns.

#![forbid(unsafe_code)]

mod color_spaces;
mod cursors;
mod display_data;
mod displays;
pub mod event_stream;
mod events;
mod hot_keys;
mod key_focus;
mod menu_bar;
mod properties;
mod session_dictionary;
mod show_hide;
mod spaces;
mod structural_regions;
mod updates;
mod window_lists;

use derive_more::{AsRef, From};
use sugarplum_skylight_protocol_base::calls;
use sugarplum_skylight_protocol_base::formats::plist::{Plist, Value};

pub use color_spaces::*;
pub use cursors::*;
pub use display_data::*;
pub use displays::*;
pub use events::*;
pub use hot_keys::*;
pub use key_focus::*;
pub use menu_bar::*;
pub use properties::*;
pub use session_dictionary::*;
pub use show_hide::*;
pub use spaces::*;
pub use structural_regions::*;
pub use updates::*;
pub use window_lists::*;

calls! {
    /// A decoded connection-level call.
    ConnectionCall -> ConnectionReply {
        OnScreenCount(GetOnScreenWindowCount),
        WindowList(GetWindowListWithTags),
        HotKeyRepresentation(GetSymbolicHotKeyRepresentation),
        HotKeyEnabled(IsSymbolicHotKeyEnabled),
        SetHotKeyEnabled(SetSymbolicHotKeyEnabled),
        HotKeyValue(GetSymbolicHotKeyValue),
        HotKeyValues(GetSymbolicHotKeyValuesAndStates),
        SetHotKey(SetHotKey),
        RemoveHotKey(RemoveHotKey),
        WaitCursor(ForceWaitCursorActive),
        Spinning(ConnectionSetSpinning),
        PressureConfiguration(SetPressureConfigurationOverride),
        RegisterColorSpace(RegisterColorSpace),
        Coalesce(CoalesceEventsInMask),
        DisableUpdate(DisableUpdateForConnection),
        ReenableUpdate(ReenableUpdateForConnectionSync),
        HotKey(SetSymbolicHotKeyWithOption),
        SeedValid(DisplayChangedSeedCheckValidity),
        CompleteService(CompleteServiceReq),
        ShowHide(AppShowHideOp),
        ColorSpace(CopyColorSpace),
        KeyFocus(GetKeyFocusProcess),
        StealKeyFocus(StealKeyFocusReturningID),
        ReleaseKeyFocus(ReleaseKeyFocusWithID),
        InterruptMenuBar(InterruptMenuBarReveal),
        EnsureSpace(EnsureSpaceSwitchToActiveProcess),
        Dequeue(DequeueHideOrShowServiceReq),
        CursorRegistered(IsCursorRegistered),
        SetCursor(SetRegisteredCursor),
        RegisterCursor(RegisterCursorImages),
        ShowCursor(ShowCursor),
        ObscureCursor(ObscureCursor),
        GetProperty(GetConnectionProperty),
        SetProperty(SetConnectionProperty),
        EventStream(GetPortStreamOutofline),
        DisplayDataPort(GetRealtimeDisplayDataShmemPort),
        RefreshTiming(DisplayGetRefreshTiming),
        PresetCount(DisplayGetPresetCount),
        ThermallyLimited(DisplayIsThermallyLimited),
        DisplayInfo(CopyDisplayInfoDictionary),
        Accelerator(AcceleratorForDisplayNumber),
        DisplayService(ServiceForDisplayNumber),
        ReserveRegions(ReserveStructuralRegionIDRange),
        AddRegion(AddStructuralRegionOfType),
        RegionEventMask(StructuralRegionSetEventMask),
        RegionClipped(StructuralRegionSetClippedByWindow),
        RegionShape(StructuralRegionSetShape),
        RemoveRegion(RemoveStructuralRegion),
        TrackingEnabled(TrackingRegionSetIsEnabled),
        TrackingForceConfig(TrackingRegionSetForceConfig),
        KeyTable(SetKeyTranslationTable),
        BackgroundMask(SetBackgroundEventMaskAndShape),
        Spaces(CopySpaces),
        SpacesForWindows(CopySpacesForWindows),
        SessionDictionary(CopySessionClientDictionary),
        AuxConnection(SetAuxConn),
        RegisterKey(RegisterForKey),
        HotKeyMode(SetGlobalHotKeyOperatingMode),
        ExitKeyMode(ExitSpecialKeyMode),
        EventCapture(SetEventCapture),
        CursorScale(GetCursorScale),
    }
}

/// What a trackpad with pressure sensing does: a property list, or no bytes for no configuration.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(Plist, Vec<u8>)]
#[as_ref([u8])]
pub struct PressureConfiguration(Plist);

impl PressureConfiguration {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether Apple's server takes it: none, or a dictionary with 1 for `Version` and, for `Behaviors`, an array of
    /// dictionaries that each have a number for `BehaviorID` (`_mthid_unserializeGestureConfiguration` in MultitouchSupport).
    /// That function also reads property lists that are not binary, which no client sends.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        fn is_configuration(value: &Value) -> bool {
            let entry = |key| value.as_dictionary()?.get(key);
            let is_behavior = |behavior: &Value| {
                let id = behavior.as_dictionary().and_then(|it| it.get("BehaviorID"));
                matches!(id, Some(Value::Integer(_) | Value::Real(_)))
            };
            entry("Version").and_then(Value::as_signed_integer) == Some(1)
                && entry("Behaviors")
                    .and_then(Value::as_array)
                    .is_some_and(|behaviors| behaviors.iter().all(is_behavior))
        }
        self.0.is_empty() || self.0.read().is_some_and(|value| is_configuration(&value))
    }
}

#[cfg(test)]
mod tests;
