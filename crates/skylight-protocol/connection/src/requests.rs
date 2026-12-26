//! The connection-level requests, and the enum that decodes them.

mod base;
mod impls;

use euclid::{Point2D, Size2D};
use sugarplum_models::{
    ColorSpaceId, ConnectionId, Desktop, DisplayChangedSeed, DisplayId, EventMask, KeyFocusId,
    KeyFocusOptions, PortHandle, ProcessSerialNumber, SpaceMask, StructuralRegionId,
    SymbolicHotKey, UpdateSeed, WindowId, WindowLocal, WindowTags,
};
use sugarplum_skylight_protocol_base::body::{List, Name, OutOfLine, OutOfLineList};
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::formats::region::{Region, Unestablished};
use sugarplum_skylight_protocol_base::replies::{ArrayReply, WordsReply};
use sugarplum_skylight_protocol_base::{calls, request};
use sugarplum_skylight_protocol_session::display_state::DisplayUnit;

use super::{
    CursorImage, EventCaptureOptions, HotKeyId, HotKeyMode, HotKeyOptions, KeyEquivalent,
    PressureConfiguration, SerializedColorSpace, ServiceRequestId, SpecialKey, UndecodedWords,
};
use crate::replies::{
    AcceleratorForDisplayNumberReply, DequeueHideOrShowServiceReqReply, GetCursorScaleReply,
    GetKeyFocusProcessReply, GetRealtimeDisplayDataShmemPortReply,
    GetSymbolicHotKeyRepresentationReply, GetSymbolicHotKeyValueReply,
    GetSymbolicHotKeyValuesAndStatesReply, GetWindowListWithTagsReply, RegisterColorSpaceReply,
    ReserveStructuralRegionIDRangeReply, ServiceForDisplayNumberReply,
    StealKeyFocusReturningIDReply,
};

pub use base::*;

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

request! {
    /// `CoalesceEventsInMask` (29408): which events the server may coalesce for this connection, by its name.
    ///
    /// - **Reply:** a status.
    /// - **Samples:** 34, all with the mask `0x20000000`.
    ///
    /// The mask is not understood: nothing recorded shows that its bits are those of an [`EventMask`].
    #[derive(Copy)]
    CoalesceEventsInMask = 29408 -> () {
        /// The mask, not understood.
        mask: u32,
    }
}
request! {
    /// `DisableUpdateForConnection` (29236): stop the connection's window updates from reaching the screen until
    /// [`ReenableUpdateForConnectionSync`].
    ///
    /// - **Reply:** none.
    /// - **Samples:** 279. The word is 1 in all.
    ///
    /// The server counts them and does not batch anything yet.
    #[derive(Copy)]
    DisableUpdateForConnection = 29236 -> () {
        /// Probably a count of the connection's updates to disable.
        count: u32,
    }
}
/// `ReenableUpdateForConnectionSync` (29238): the counterpart of [`DisableUpdateForConnection`].
///
/// - **Request:** complex: two port descriptors, both `MOVE_SEND`, which the relay turns into handles, then one word.
/// - **Reply:** none. It is synchronous all the same, because the thread that sent it waits on the semaphore it
///   carries, for at most a second, so the server must have that signalled.
/// - **Samples:** 279.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReenableUpdateForConnectionSync {
    /// The first descriptor: the port `SLSReenableUpdateTokenCoalescing` was given, which Apple's server coalesces the
    /// connection's visual updates on. Null in all 72 decoded samples, and not acted on.
    pub coalescing_port: PortHandle,
    /// The second descriptor: a send right to a semaphore the client made, to signal once the update has been shown. Null
    /// if the client has none to wait on.
    pub semaphore: PortHandle,
    /// The highest seed given to `SLSReenableUpdateTokenWithSeed` since the last call, 0 if none was.
    pub seed: UpdateSeed,
}

request! {
    /// `SetSymbolicHotKeyWithOption` (29409): enable or disable a symbolic hot key.
    ///
    /// - **Reply:** a status.
    /// - **Samples:** 56. The kind is 2 to 5, the hot key `0xa3`, `0xa4`, `0xaf`, `0xb0` or `0xbd`, and the option 0 or
    ///   1.
    ///
    /// The hot keys are Big Sur's `CGSSymbolicHotKey` numbers. The meanings of the words are from the names and are not
    /// confirmed.
    #[derive(Copy, Eq)]
    SetSymbolicHotKeyWithOption = 29409 -> () {
        /// Not understood: 2 to 5.
        kind: u32,
        /// Not understood: 0.
        zero: u32,
        /// The hot key.
        hot_key: SymbolicHotKey,
        /// Not understood: 0 or 1.
        option: u32,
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
    /// `CompleteServiceReq` (29341): an app says it has done a show or hide request.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 10, with request ids such as `0xc`.
    #[derive(Copy)]
    CompleteServiceReq = 29341 -> () {
        /// The id of the show or hide request.
        id: ServiceRequestId,
        /// Not understood: 0.
        zero: u32,
    }
}
request! {
    /// `AppShowHideOp` (29343): ask another process to show or hide.
    ///
    /// - **Reply:** a status: 0 also for a process that does not exist, and -600 if the request can't be delivered.
    /// - **Samples:** 10. The operation is 7 in 6 and 2 in 4, and the targets are TextEdit (`0x2f02f`) and Calculator
    ///   (`0x33033`). All have a reply port, and the recordings have no `rep` for them.
    ///
    /// The target takes the request with [`DequeueHideOrShowServiceReq`]. On Big Sur one request waits for each process, and
    /// a newer one replaces it.
    #[derive(Copy)]
    AppShowHideOp = 29343 -> () {
        /// The operation: 2 hides the process, 3 and 7 show it, 4 hides the others and 6 shows all, as 3 does for psn 0:0. 5
        /// and any other number do nothing and are answered with 0.
        op: u32,
        /// The target process.
        psn: ProcessSerialNumber,
    }
}
request! {
    /// `CopyColorSpace` (29854): the serialized color space the client registered under an identifier.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a binary plist.
    /// - **Samples:** 50, of two identifiers: `0x7ba06ee3` (3834 bytes) and `0xdf7d28d9` (61 bytes).
    #[derive(Copy)]
    CopyColorSpace = 29854 -> ArrayReply<Self> {
        /// The color space's identifier.
        id: ColorSpaceId,
    }
}
request! {
    /// `GetOnScreenWindowCount` (29268): how many of a connection's windows are on screen.
    ///
    /// - **Request:** 36 bytes.
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the count.
    /// - **Samples:** 96.
    ///
    /// Connection id 0 asks for all windows, and any client may ask about any connection.
    #[derive(Copy)]
    GetOnScreenWindowCount = 29268 -> WordsReply<Self, 1> {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
    }
}
request! {
    /// `IsSymbolicHotKeyEnabled` (29813): whether a symbolic hot key is enabled.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word: 1, or 0 for a
    ///   disabled key and for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 29, of ids `0xa4` and `0x3c`.
    #[derive(Copy)]
    IsSymbolicHotKeyEnabled = 29813 -> WordsReply<Self, 1> {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `SetSymbolicHotKeyEnabled` (29814): turn a symbolic hot key on or off for the whole session.
    ///
    /// - **Request:** session port.
    /// - **Reply:** a status: 1007 for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 8, all turning `0x9c` off.
    #[derive(Copy)]
    SetSymbolicHotKeyEnabled = 29814 -> () {
        /// The hot key.
        hot_key: SymbolicHotKey,
        /// Whether it is on.
        enabled: bool,
    }
}

request! {
    /// `GetSymbolicHotKeyRepresentation` (29822): what a symbolic hot key is pressed with.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyRepresentationReply`](super::GetSymbolicHotKeyRepresentationReply), or status
    ///   1007 alone for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 24, all of id `0xa4`.
    #[derive(Copy)]
    GetSymbolicHotKeyRepresentation = 29822 -> GetSymbolicHotKeyRepresentationReply {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValue` (29811): the key a symbolic hot key is pressed with.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyValueReply`](super::GetSymbolicHotKeyValueReply), or status 1007 for an id above
    ///   [`LAST_SYMBOLIC_HOT_KEY`] and for a hot key that is not a key
    ///   ([`HotKeyTrigger::Key`](super::HotKeyTrigger::Key)).
    /// - **Samples:** 30.
    #[derive(Copy, Eq)]
    GetSymbolicHotKeyValue = 29811 -> GetSymbolicHotKeyValueReply {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValuesAndStates` (29815): the keys of several symbolic hot keys and whether each is enabled.
    ///
    /// - **Request:** session port.
    /// - **Reply:** [`GetSymbolicHotKeyValuesAndStatesReply`](super::GetSymbolicHotKeyValuesAndStatesReply), or status
    ///   1001 if any id is above [`LAST_SYMBOLIC_HOT_KEY`].
    /// - **Samples:** 12, each of 15 ids.
    #[derive(Eq)]
    GetSymbolicHotKeyValuesAndStates = 29815 -> GetSymbolicHotKeyValuesAndStatesReply {
        /// The hot keys.
        hot_keys: Vec<SymbolicHotKey> as List<MAX_ASKED_HOT_KEYS>,
    }
}

request! {
    /// `SetHotKey` (29400): ask for an event whenever a key is pressed, whichever app has the keyboard.
    ///
    /// - **Reply:** a status: 1001 for modifiers that are none a hot key can have ([`Self::has_valid_modifiers`]).
    /// - **Samples:** 6 in `goal27-mig-menu3`, the recording of Calculator's menu: Control-F4 and Control-F6 while a
    ///   menu is open.
    #[derive(Copy, Eq)]
    SetHotKey = 29400 -> () {
        /// The client's number for it. One that it has already set is replaced.
        id: HotKeyId,
        /// The key.
        key: KeyEquivalent,
        /// None in every sample.
        options: HotKeyOptions,
    }
}

request! {
    /// `RemoveHotKey` (29403): take back a hot key of [`SetHotKey`].
    ///
    /// - **Reply:** a status: 1007 for a number the connection has not set.
    /// - **Samples:** 6 in `goal27-mig-menu3`, when the menu closes.
    #[derive(Copy, Eq)]
    RemoveHotKey = 29403 -> () {
        /// The client's number for it.
        id: HotKeyId,
    }
}

request! {
    /// `ForceWaitCursorActive` (29327): turn the wait cursor of the connection on or off.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 6 in `goal27-mig-menu3`, all off.
    #[derive(Copy, Eq)]
    ForceWaitCursorActive = 29327 -> () {
        /// Whether it is on.
        active: bool,
    }
}

request! {
    /// `ConnectionSetSpinning` (29582): whether the app has stopped responding.
    ///
    /// - **Reply:** a status, always 0.
    /// - **Samples:** none; the layout is from the stub.
    ///
    /// The server shows the wait cursor over the app's windows while it has.
    #[derive(Copy, Eq)]
    ConnectionSetSpinning = 29582 -> () {
        /// Whether it has.
        spinning: bool,
    }
}

request! {
    /// `SetPressureConfigurationOverride` (29592): what a trackpad with pressure sensing does while the app handles
    /// events.
    ///
    /// - **Request:** complex: the configuration is out of line.
    /// - **Reply:** none.
    /// - **Samples:** 8.
    #[derive(Eq)]
    SetPressureConfigurationOverride = 29592 -> () {
        /// Must be 0, else the server answers 1001 and changes nothing.
        reserved: u64,
        /// The configuration.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `GetWindowListWithTags` (29266): a connection's windows by their tags, front to back.
    ///
    /// - **Request:** 60 bytes.
    /// - **Reply:** [`GetWindowListWithTagsReply`](super::GetWindowListWithTagsReply).
    /// - **Samples:** 44. Both masks are 0 and the on-screen flag is 1 in all.
    ///
    /// Connection id 0 asks for all windows, and any client may ask about any connection. A window is listed if any one
    /// bit of `any_set` is set in its first 64 tags and any one bit of `any_clear` is clear in them; a mask of 0 takes
    /// every window.
    #[derive(Copy)]
    GetWindowListWithTags = 29266 -> GetWindowListWithTagsReply {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
        /// The most windows to list.
        max: u32,
        /// Whether to list only the windows that are on screen.
        on_screen: bool,
        /// Tags of which a listed window has at least one set, or none for any window.
        any_set: WindowTags,
        /// Tags of which a listed window has at least one clear, or none for any window.
        any_clear: WindowTags,
    }
}

request! {
    /// `RegisterColorSpace` (29853): make the server know a serialized color space and name it.
    ///
    /// - **Request:** session port, 56 bytes, complex: one out-of-line descriptor, the NDR record and the byte count,
    ///   which must be the descriptor's size.
    /// - **Reply:** [`RegisterColorSpaceReply`](super::RegisterColorSpaceReply).
    /// - **Samples:** 8, of one payload: the 3834-byte binary plist of an ICC profile, the same bytes
    ///   [`recorded_color_space`](super::recorded_color_space) has for `0x7ba06ee3`.
    #[derive(Eq)]
    RegisterColorSpace = 29853 -> RegisterColorSpaceReply {
        /// The color space.
        color_space: SerializedColorSpace as OutOfLine,
    }
}

request! {
    /// `GetKeyFocusProcess` (29339): which process has the keyboard.
    ///
    /// - **Reply:** [`GetKeyFocusProcessReply`](super::GetKeyFocusProcessReply).
    /// - **Samples:** 45.
    GetKeyFocusProcess = 29339 -> GetKeyFocusProcessReply
}
request! {
    /// `StealKeyFocusReturningID` (29337): send the keys to this connection, though its app is not the front one.
    ///
    /// - **Reply:** [`StealKeyFocusReturningIDReply`](super::StealKeyFocusReturningIDReply), or status -600 for a connection
    ///   without an application and 1010 for the front app while nobody has taken the keys.
    /// - **Samples:** 4, and 4 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    StealKeyFocusReturningID = 29337 -> StealKeyFocusReturningIDReply {
        /// How to take them: `0x880` in the four, `0xc80` twice and `0x80` twice in the others.
        options: KeyFocusOptions,
    }
}
request! {
    /// `ReleaseKeyFocusWithID` (29338): give back the keys that one [`StealKeyFocusReturningID`] took.
    ///
    /// - **Reply:** a status: -600 for a connection without an application, -50 for the id 0 and 1010 for an unknown one.
    /// - **Samples:** 4, and 4 in `goal27-mig-status-items`.
    #[derive(Copy, Eq)]
    ReleaseKeyFocusWithID = 29338 -> () {
        /// The id the taking was answered.
        id: KeyFocusId,
    }
}
request! {
    /// `InterruptMenuBarReveal` (29628): stop the animation that shows a hidden menu bar.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 6 in `goal27-mig-status-items`.
    ///
    /// The meaning is from the name.
    InterruptMenuBarReveal = 29628 -> ()
}
request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): not understood beyond the name.
    ///
    /// - **Request:** 24 bytes, no arguments.
    /// - **Reply:** none.
    /// - **Samples:** 8.
    EnsureSpaceSwitchToActiveProcess = 29650 -> ()
}
request! {
    /// `DequeueHideOrShowServiceReq` (29448): take the next show or hide request for this process.
    ///
    /// - **Reply:** [`DequeueHideOrShowServiceReqReply`](super::DequeueHideOrShowServiceReqReply).
    /// - **Samples:** 10. The operation is 3 in 6 and 2 in 4, where [`AppShowHideOp`] had 7 and 2.
    DequeueHideOrShowServiceReq = 29448 -> DequeueHideOrShowServiceReqReply
}
request! {
    /// `IsCursorRegistered` (29329): whether a cursor name is registered.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 24: `com.apple.coregraphics.Arrow` is true in 16 and `com.apple.coregraphics.IBeam` in 4, and
    ///   `com.apple.cursor.34` is false in 3 and true in 1.
    #[derive(Eq)]
    IsCursorRegistered = 29329 -> bool {
        /// The cursor's name.
        name: String as Name,
    }
}
request! {
    /// `SetRegisteredCursor` (29328): make a registered cursor the current one.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 70.
    #[derive(Eq)]
    SetRegisteredCursor = 29328 -> () {
        /// The cursor's name.
        name: String as Name,
    }
}
/// `RegisterCursorImages` (29493): give a cursor a name, for [`SetRegisteredCursor`] to use it by.
///
/// - **Client:** `SLSRegisterCursorWithImages`, whose arguments the flags are.
/// - **Request:** complex: the pixels are out of line.
/// - **Reply:** [`RegisterCursorImagesReply`](super::RegisterCursorImagesReply), or status 1001 for an image that is
///   not inside the pixels.
/// - **Samples:** 3, and 1 in `goal27-mig-dock`.
///
/// A cursor that had the name is replaced.
#[derive(Clone, Debug, PartialEq)]
pub struct RegisterCursorImages {
    /// The cursor's name, such as `com.apple.cursor.13`. One without a name is not registered.
    pub name: String,
    /// Whether the name is for every connection and outlives this one: true in every sample. Otherwise it is for this
    /// connection alone.
    pub for_session: bool,
    /// Whether the connection takes the cursor at once: true in every sample.
    pub make_current: bool,
    /// Its size in points.
    pub size: Size2D<f32, Desktop>,
    /// The point of it that is at the pointer.
    pub hot_spot: Point2D<f32, Desktop>,
    /// How many frames it has: 1 in every sample.
    pub frames: u32,
    /// How long each frame is shown, in seconds: 0 in every sample.
    pub frame_duration: f32,
    /// Its drawings: at 1 and 2 pixels to a point in every sample.
    pub images: Vec<CursorImage>,
    /// The pixels of all images, four bytes each.
    pub pixels: Vec<u8>,
}

request! {
    /// `ShowCursor` (29817): undo one `HideCursor` of a connection, or all of them.
    ///
    /// - **Request:** session port.
    /// - **Reply:** none. The status is always 0.
    /// - **Samples:** 6 in `goal27-mig-menu3`.
    ///
    /// The server counts a connection's hides.
    #[derive(Copy, Eq)]
    ShowCursor = 29817 -> () {
        /// The connection. Nothing is done for 0 or one that does not exist.
        cid: ConnectionId,
        /// Whether to forget every hide, instead of one: true in every sample.
        force: bool,
    }
}
request! {
    /// `ObscureCursor` (29818): hide the cursor until the pointer moves, as an app does while the user types.
    ///
    /// - **Request:** session port.
    /// - **Reply:** a status: 1001 for connection 0 and one that does not exist.
    /// - **Samples:** 100, and the status is 0 in all.
    #[derive(Copy, Eq)]
    ObscureCursor = 29818 -> () {
        /// The connection that asks. Nothing is hidden for one that may not set the cursor.
        cid: ConnectionId,
    }
}
request! {
    /// `GetConnectionProperty` (29382): a connection property by name.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of the value as a binary plist,
    ///   empty if it is not set.
    /// - **Samples:** 11, all of `ConnectionDefaultSpace`, and the reply is empty in all. The connection id is the
    ///   sender's own in 3 of 3.
    #[derive(Eq)]
    GetConnectionProperty = 29382 -> ArrayReply<Self> {
        /// The connection.
        cid: ConnectionId,
        /// The key.
        name: String as Name,
    }
}

request! {
    /// `SetConnectionProperty` (29381): set a connection property.
    ///
    /// - **Request:** complex: the same layout as `SetWindowProperty` without the window. The key is an inline string,
    ///   then the byte count of the value, a one-object binary plist, out of line.
    /// - **Reply:** none.
    /// - **Samples:** 38, of `suspendResume` and `SetsCursorInBackground`.
    ///
    /// The plist is kept as sent.
    #[derive(Eq)]
    SetConnectionProperty = 29381 -> () {
        /// The connection: the sender's own id in 9 of 9.
        cid: ConnectionId,
        /// The key.
        key: String as Name,
        /// The value.
        plist: Plist as OutOfLine,
    }
}

request! {
    /// `GetPortStreamOutofline` (29317): fetch the connection's queued events, which WindowServer announced with a bare
    /// wakeup message on the connection's event port.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) whose out-of-line bytes are a
    ///   stream of records, events and connection notifications, in [`event_stream`](super::event_stream)'s format. An empty
    ///   stream is the answer for "nothing queued".
    /// - **Samples:** 1777, of which 841 had nothing to deliver. The others in `goal27-mig-paired-3` have 1 to 10
    ///   records and at most 1720 bytes.
    GetPortStreamOutofline = 29317 -> ArrayReply<Self>
}
request! {
    /// `GetRealtimeDisplayDataShmemPort` (29703): a memory entry with the realtime display data.
    ///
    /// - **Request:** connection port. One word: the display id, which `SetMenuBars` carries too.
    /// - **Reply:** [`GetRealtimeDisplayDataShmemPortReply`](super::GetRealtimeDisplayDataShmemPortReply).
    /// - **Samples:** 1235, all of display `0x5b81c5c0`.
    ///
    /// The client maps 0x40 bytes of the page read-only (`shmem::Page::access`); their contents are not known.
    #[derive(Copy)]
    GetRealtimeDisplayDataShmemPort = 29703 -> GetRealtimeDisplayDataShmemPortReply {
        /// The display.
        display: DisplayId,
    }
}
request! {
    /// `DisplayGetRefreshTiming` (30023): the display's refresh timing.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of four words.
    /// - **Samples:** 1235, always right after [`GetRealtimeDisplayDataShmemPort`] and with the same word. The reply is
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
    /// `ReserveStructuralRegionIDRange` (29645): reserve a range of structural region ids.
    ///
    /// - **Reply:** [`ReserveStructuralRegionIDRangeReply`](super::ReserveStructuralRegionIDRangeReply).
    /// - **Samples:** 12, each of 1000 ids (`0x3e8`).
    #[derive(Copy)]
    ReserveStructuralRegionIDRange = 29645 -> ReserveStructuralRegionIDRangeReply {
        /// How many ids to reserve.
        count: u32,
        /// Not understood: 0.
        zero: u32,
    }
}
request! {
    /// `StructuralRegionSetEventMask` (29598): set a structural region's event mask.
    ///
    /// - **Request:** the region's `u64` id (low, high) and a 32-bit mask.
    /// - **Reply:** none.
    /// - **Samples:** 1089, all with the mask `0x04400034`.
    #[derive(Copy)]
    StructuralRegionSetEventMask = 29598 -> () {
        /// The region.
        id: StructuralRegionId,
        /// The events it receives.
        mask: EventMask,
    }
}
request! {
    /// `StructuralRegionSetClippedByWindow` (29599): set the window that clips a structural region, by its name.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 169. The word after the id is 0 in all.
    #[derive(Copy)]
    StructuralRegionSetClippedByWindow = 29599 -> () {
        /// The region.
        id: StructuralRegionId,
        /// Presumably the window that clips it, 0 for none: 0 in every sample.
        window: WindowId,
    }
}
request! {
    /// `RemoveStructuralRegion` (29594): remove a structural region.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 1110.
    #[derive(Copy)]
    RemoveStructuralRegion = 29594 -> () {
        /// The region.
        id: StructuralRegionId,
    }
}
request! {
    /// `TrackingRegionSetIsEnabled` (29601): turn a tracking region on or off.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 1270. The flag is 1 in 750 and 0 in 520.
    #[derive(Copy)]
    TrackingRegionSetIsEnabled = 29601 -> () {
        /// The region.
        id: StructuralRegionId,
        /// Whether it is enabled.
        enabled: bool,
    }
}

request! {
    /// `TrackingRegionSetForceConfig` (29602): what a trackpad with pressure sensing does while the pointer is in a
    /// tracking region.
    ///
    /// - **Reply:** a status, which the client waits for without a time limit: 0, 1001 for a region that does not
    ///   exist, 1010 for one of another process and 1000 for a configuration that is not
    ///   [valid](PressureConfiguration::is_valid).
    /// - **Samples:** none; the layout is from the client and the stub.
    #[derive(Eq)]
    TrackingRegionSetForceConfig = 29602 -> () {
        /// The region.
        id: StructuralRegionId,
        /// The configuration. None removes the region's.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `AddStructuralRegionOfType` (29593): add a structural region (a hit-test or tracking area) to a window.
    ///
    /// - **Request:** complex, the shape is out of line: a kind, the window, a parent region's id (`u64`), a layer context's
    ///   id, the region's byte count, a word with a flag, and the region's id (`u64`, from
    ///   [`ReserveStructuralRegionIDRange`]).
    /// - **Reply:** none. The server has a status for each request that it refuses, but the client sends no reply port.
    /// - **Samples:** 1194. The kind is 1, and the parent and the word with the flag are 0 in all. The layer context is nonzero
    ///   in some requests of the open-and-save panel service, which also names window 0.
    ///
    /// At most one of the parent and the layer context may be set, and window 0 needs one of them.
    #[derive(Eq)]
    AddStructuralRegionOfType = 29593 -> () {
        /// The region type: 0 for a structural region and 1 for a tracking region. The server refuses a higher one.
        kind: u32,
        /// The window it belongs to.
        wid: WindowId,
        /// The three words after the window, carried and sent back unchanged: the first two are the id of the region this one
        /// goes inside, as a `u64`, and the third is the id of a layer context. Each is 0 for none.
        undecoded: UndecodedWords<3>,
        /// The shape in window coordinates: the recorded shapes include the title bar's buttons at 7 6 to 61 22 and boxes starting
        /// at -4, and extend to 330 in a window whose frame was 326 wide at x=171, so they are not desktop coordinates.
        shape: Region<WindowLocal> as OutOfLine,
        /// The word after the byte count, 0 in the samples. Its low byte says that the shape has its origin at the bottom; the
        /// rest is padding.
        after_count: u32,
        /// The id.
        id: StructuralRegionId,
    }
}

request! {
    /// `StructuralRegionSetShape` (29595): replace a structural region's shape.
    ///
    /// - **Request:** complex, the region is out of line: the id (`u64`) and the region's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 89.
    #[derive(Eq)]
    StructuralRegionSetShape = 29595 -> () {
        /// The id.
        id: StructuralRegionId,
        /// The new shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

request! {
    /// `SetKeyTranslationTable` (29426): the keyboard's translation table.
    ///
    /// - **Request:** complex, the table is out of line: its byte count.
    /// - **Reply:** none.
    /// - **Samples:** 17, each of 5032 bytes (`02 10 00 01 ec 00 00 00 08 ...`, the `uchr` data `UCKeyTranslate` reads,
    ///   in the first 4096 bytes the dump keeps).
    #[derive(Eq)]
    SetKeyTranslationTable = 29426 -> () {
        /// The table as sent.
        table: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `SetBackgroundEventMaskAndShape` (29253): the events this connection wants wherever its windows are, and where on
    /// the screen it wants them.
    ///
    /// - **Client:** `SLSSetBackgroundEventMask`, which sets the mask alone, and `SLSSetBackgroundEventMaskAndShape`.
    /// - **Request:** complex, the shape is out of line: the mask, the shape's byte count and whether the shape is set.
    /// - **Reply:** none.
    /// - **Samples:** 88. 34 set a mask alone, 34 a shape, and 20 set a zero mask and no shape.
    #[derive(Eq)]
    SetBackgroundEventMaskAndShape = 29253 -> () {
        /// The events it wants. With an empty mask it gets none, and keeps its shape.
        mask: EventMask,
        /// The shape, if [`sets_shape`](Self::sets_shape); otherwise it is not looked at. A [null](Region::is_null) one
        /// leaves the connection without a shape. The recorded ones are the whole 1280x800 display, its left and right
        /// edges, and part of its top edge, one point wide: desktop points by the look of it, but with one display at the
        /// origin nothing rules out another unit.
        shape: Region<Unestablished> as OutOfLine,
        /// Whether the shape replaces the connection's. If not, the connection keeps the one it has.
        sets_shape: bool,
    }
}

request! {
    /// `CopySpaces` (29524): the Space ids a mask selects.
    ///
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` ids, whose count is the
    ///   number of ids.
    /// - **Samples:** 50, all with the mask `0x80007`. The reply is the one Space `1` on the reference VM.
    #[derive(Copy)]
    CopySpaces = 29524 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
    }
}

request! {
    /// `CopySpacesForWindows` (29525): the Spaces that hold windows.
    ///
    /// - **Request:** complex, one out-of-line array of `u32` window ids: a mask and the number of windows, which must
    ///   equal the array's size over four, rounded down, else `MIG_TYPE_ERROR`.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of `u64` Space ids, whose count is
    ///   the number of ids.
    /// - **Samples:** 42, each of one window, with the masks `0x10007` and `0x40007`.
    #[derive(Eq)]
    CopySpacesForWindows = 29525 -> ArrayReply<Self> {
        /// Which Spaces to report.
        mask: SpaceMask,
        /// The windows.
        windows: Vec<WindowId> as OutOfLineList,
    }
}

request! {
    /// `CopySessionClientDictionary` (29016): the session's description for a client.
    ///
    /// - **Request:** service port. Three words: the client's audit session id, its user id and a 0 that is not
    ///   understood.
    /// - **Reply:** [`ArrayReply`](sugarplum_skylight_protocol_base::replies::ArrayReply) of a binary plist, see
    ///   [`session_dictionary`](super::session_dictionary).
    /// - **Samples:** 20. The words are (100006, 501, 0) in all.
    #[derive(Copy)]
    CopySessionClientDictionary = 29016 -> ArrayReply<Self> {
        /// The client's audit session id.
        audit_session: u32,
        /// The client's user id.
        uid: u32,
        /// Not understood: 0.
        zero: u32,
    }
}

request! {
    /// `SetAuxConn` (29351): say that another connection belongs to the sender's application, such as the second one
    /// that Dock opens.
    ///
    /// - **Reply:** none. The status is -600 for a process with no application, 1002 for a connection that does not
    ///   exist or a process that is not the sender's, and 1010 if the connection belongs to another application.
    /// - **Samples:** 12, and 7 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    SetAuxConn = 29351 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The other connection.
        cid: ConnectionId,
    }
}

request! {
    /// `RegisterForKey` (29344): become the process that a special key is for, or stop being it.
    ///
    /// - **Reply:** a status: -600 for a process with no application, -50 for a key past [`SpecialKey::LAST`], 1010 for
    ///   a process that is not the sender's or does not have the key it gives back, and 1011 for a key that another
    ///   process has.
    /// - **Samples:** 4 in `goal27-mig-dock`.
    #[derive(Copy, Eq)]
    RegisterForKey = 29344 -> () {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The key: Dock registers for 1 and 2.
        key: SpecialKey,
        /// Whether to register, true in every sample, or to give the key back.
        register: bool,
    }
}

request! {
    /// `SetGlobalHotKeyOperatingMode` (29410): which hot keys work while this connection says so.
    ///
    /// - **Reply:** a status, 0.
    /// - **Samples:** 2 in `goal27-mig-dock`. Dock sends 2 when the app switcher opens and 0 when it closes.
    #[derive(Copy, Eq)]
    SetGlobalHotKeyOperatingMode = 29410 -> () {
        /// The mode.
        mode: HotKeyMode,
    }
}

request! {
    /// `ExitSpecialKeyMode` (29348): end the mode a special key is in.
    ///
    /// - **Reply:** none. The status is 0 whatever the server makes of it.
    /// - **Samples:** 1 in `goal27-mig-dock`. Dock sends it when the app switcher closes.
    #[derive(Copy, Eq)]
    ExitSpecialKeyMode = 29348 -> () {
        /// The key, or [`SpecialKey::ANY`], as in the sample.
        key: SpecialKey,
    }
}

request! {
    /// `SetEventCapture` (29255): send events to this connection, whatever window they are for.
    ///
    /// - **Reply:** none. The status is 1001 for a window that does not exist and 1014 while another connection has an
    ///   exclusive capture.
    /// - **Samples:** 1 in `goal27-mig-dock`. The app switcher sends it.
    #[derive(Copy, Eq)]
    SetEventCapture = 29255 -> () {
        /// A window, or 0 for none, as in the sample.
        wid: WindowId,
        /// The events, or none to end the capture. `0x3fc010fe` in the sample: everything of the mouse, the scroll wheel and
        /// tablets, modifier changes and the events 28 and 29, but no keys.
        mask: EventMask,
        /// How to capture them: 1 in the sample.
        options: EventCaptureOptions,
    }
}

request! {
    /// `GetCursorScale` (29335): how much larger than normal the user has made the cursor.
    ///
    /// - **Reply:** [`GetCursorScaleReply`](super::GetCursorScaleReply).
    /// - **Samples:** 3, and 1 in `goal27-mig-dock`.
    GetCursorScale = 29335 -> GetCursorScaleReply
}
