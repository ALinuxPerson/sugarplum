//! The connection-level requests, and the enum that decodes them.

mod base;
mod impls;

use euclid::{Point2D, Size2D};
use sugarplum_models::{
    ColorSpaceId, ConnectionId, Desktop, DisplayChangedSeed, DisplayId, EventMask, PortHandle,
    ProcessSerialNumber, SpaceMask, StructuralRegionId, SymbolicHotKey, UpdateSeed, WindowId,
    WindowLocal, WindowTags,
};

use super::{
    CursorImage, EventCaptureOptions, HotKeyId, HotKeyMode, HotKeyOptions, KeyEquivalent,
    PressureConfiguration, SerializedColorSpace, SpecialKey, UndecodedWords,
};
use crate::body::{List, Name, OutOfLine, OutOfLineList};
use crate::formats::plist::Plist;
use crate::formats::region::{Region, Unestablished};
use crate::macros::{calls, request};

pub use base::*;

calls! {
    /// A decoded connection-level call.
    ConnectionCall {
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
        Accelerator(AcceleratorForDisplayNumber),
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
    /// `CoalesceEventsInMask` (29408): by its name, which events the server may coalesce for this connection (34 samples,
    /// `0x20000000` in 8 of 8). The mask is not understood: nothing recorded shows that its bits are those of an
    /// [`EventMask`]. Reply: a status.
    #[derive(Copy)]
    CoalesceEventsInMask = 29408 {
        /// The mask, not understood.
        mask: u32,
    }
}
request! {
    /// `DisableUpdateForConnection` (29236): stop the connection's window updates from reaching the screen until
    /// [`ReenableUpdateForConnectionSync`] (279 samples, the first word is 1 in 72 of 72: a count, probably of the
    /// connection's updates to disable). No reply port. The server counts them and does not batch anything yet.
    #[derive(Copy)]
    DisableUpdateForConnection = 29236 {
        /// Probably a count of the connection's updates to disable.
        count: u32,
    }
}
/// `ReenableUpdateForConnectionSync` (29238): the counterpart of [`DisableUpdateForConnection`] (279 samples). Complex: two
/// port descriptors, both `MOVE_SEND`, which the relay turns into handles, then one word. No reply port in any of its 279
/// recorded requests: it is never answered. It is synchronous all the same, because the thread that sent it waits on the
/// semaphore it carries, for at most a second, so the server must have that signalled.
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
    /// `SetSymbolicHotKeyWithOption` (29409): enable or disable a symbolic hot key (56 samples). Four words:
    /// `kind` (2 to 5), 0, the hot key number (`0xa3`, `0xa4`, `0xaf`, `0xb0`, `0xbd`: Big Sur's `CGSSymbolicHotKey`
    /// numbers) and an option (0 or 1). Their meanings are from the names and are not confirmed. Reply: a status.
    #[derive(Copy)]
    SetSymbolicHotKeyWithOption = 29409 {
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
    /// `DisplayChangedSeedCheckValidity` (29672): whether a display-changed seed is still current (52 samples, seed 4).
    /// Reply: [`BoolReply`](crate::window::BoolReply), true in 12 of 12.
    #[derive(Copy)]
    DisplayChangedSeedCheckValidity = 29672 {
        /// The seed to check.
        seed: DisplayChangedSeed,
    }
}
request! {
    /// `CompleteServiceReq` (29341): an app says it has done a show or hide request (3 samples: the request id `0xc` and a
    /// 0). No reply port in any of its 10 recorded requests: it is never answered.
    #[derive(Copy)]
    CompleteServiceReq = 29341 {
        /// The id of the show or hide request.
        id: u32,
        /// Not understood: 0.
        zero: u32,
    }
}
request! {
    /// `AppShowHideOp` (29343): ask another process to show or hide (10 samples). Three words: the operation (7 in 6
    /// requests, 2 in 4: not decoded), and the target's process serial number, high word (0) then low (`0x2f02f` TextEdit, `0x33033`
    /// Calculator). Reply: a status. All 10 requests have a reply port; the recordings have no `rep` for them. The server queues
    /// a service request for the target.
    #[derive(Copy)]
    AppShowHideOp = 29343 {
        /// The operation, not decoded: 7 or 2.
        op: u32,
        /// The target process.
        psn: ProcessSerialNumber,
    }
}
request! {
    /// `CopyColorSpace` (29854, session port): the serialized color space the client registered under an identifier
    /// (50 samples, two identifiers: `0x7ba06ee3` and `0xdf7d28d9`). Reply: [`ArrayReply`](crate::session::ArrayReply) of a binary plist (3834 and
    /// 61 bytes).
    #[derive(Copy)]
    CopyColorSpace = 29854 {
        /// The color space's identifier.
        id: ColorSpaceId,
    }
}
request! {
    /// `GetOnScreenWindowCount` (29268): how many of a connection's windows are on screen (96 samples; 36 bytes, the
    /// connection id). Connection id 0 asks for all windows, and any client may ask about any connection. Reply:
    /// [`WordsReply`](crate::window::WordsReply) of one word, the count.
    #[derive(Copy)]
    GetOnScreenWindowCount = 29268 {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
    }
}
request! {
    /// `IsSymbolicHotKeyEnabled` (29813, session port): whether a symbolic hot key is enabled (29 samples, ids `0xa4` and
    /// `0x3c`). Reply: [`WordsReply`](crate::window::WordsReply) of one word: 1, or 0 for a disabled key and for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Copy)]
    IsSymbolicHotKeyEnabled = 29813 {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `SetSymbolicHotKeyEnabled` (29814, session port): turn a symbolic hot key on or off for the whole session (8 samples,
    /// all `0x9c` off). Reply: the status alone, 1007 for an id above [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Copy)]
    SetSymbolicHotKeyEnabled = 29814 {
        /// The hot key.
        hot_key: SymbolicHotKey,
        /// Whether it is on.
        enabled: bool,
    }
}

request! {
    /// `GetSymbolicHotKeyRepresentation` (29822, session port): what a symbolic hot key is pressed with (24 samples, all id
    /// `0xa4`). Reply: [`GetSymbolicHotKeyRepresentationReply`](super::GetSymbolicHotKeyRepresentationReply), or status 1007 alone for an id above
    /// [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Copy)]
    GetSymbolicHotKeyRepresentation = 29822 {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValue` (29811, session port): the key a symbolic hot key is pressed with (30 samples). Reply:
    /// [`GetSymbolicHotKeyValueReply`](super::GetSymbolicHotKeyValueReply), or status 1007 for an id above [`LAST_SYMBOLIC_HOT_KEY`] and for a hot key that is not
    /// a key ([`HotKeyTrigger::Key`](super::HotKeyTrigger::Key)).
    #[derive(Copy, Eq)]
    GetSymbolicHotKeyValue = 29811 {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

request! {
    /// `GetSymbolicHotKeyValuesAndStates` (29815, session port): the keys of several symbolic hot keys and whether each is
    /// enabled (12 samples of 15 ids). Reply: [`GetSymbolicHotKeyValuesAndStatesReply`](super::GetSymbolicHotKeyValuesAndStatesReply), or status 1001 if any id is above
    /// [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Eq)]
    GetSymbolicHotKeyValuesAndStates = 29815 {
        /// The hot keys.
        hot_keys: Vec<SymbolicHotKey> as List<MAX_ASKED_HOT_KEYS>,
    }
}

request! {
    /// `SetHotKey` (29400): ask for an event whenever a key is pressed, whichever app has the keyboard (6 samples in the
    /// recording of Calculator's menu, `goal27-mig-menu3`: Control-F4 and Control-F6 while a menu is open). Reply: a status,
    /// 1001 for modifiers that are none a hot key can have ([`Self::has_valid_modifiers`]).
    #[derive(Copy, Eq)]
    SetHotKey = 29400 {
        /// The client's number for it. One that it has already set is replaced.
        id: HotKeyId,
        /// The key.
        key: KeyEquivalent,
        /// None in every sample.
        options: HotKeyOptions,
    }
}

request! {
    /// `RemoveHotKey` (29403): take back a hot key of [`SetHotKey`] (6 samples in `goal27-mig-menu3`, when the menu closes).
    /// Reply: a status, 1007 for a number the connection has not set.
    #[derive(Copy, Eq)]
    RemoveHotKey = 29403 {
        /// The client's number for it.
        id: HotKeyId,
    }
}

request! {
    /// `ForceWaitCursorActive` (29327, no reply port): turn the wait cursor of the connection on or off (6 samples in
    /// `goal27-mig-menu3`, all off, and none in the other recordings).
    #[derive(Copy, Eq)]
    ForceWaitCursorActive = 29327 {
        /// Whether it is on.
        active: bool,
    }
}

request! {
    /// `ConnectionSetSpinning` (29582, no recording; the layout is from the stub): whether the app has stopped responding. The
    /// server shows the wait cursor over its windows while it has. Reply: a status, always 0.
    #[derive(Copy, Eq)]
    ConnectionSetSpinning = 29582 {
        /// Whether it has.
        spinning: bool,
    }
}

request! {
    /// `SetPressureConfigurationOverride` (29592, no reply port): what a trackpad with pressure sensing does while the app
    /// handles events (8 samples). The configuration is out of line.
    #[derive(Eq)]
    SetPressureConfigurationOverride = 29592 {
        /// Must be 0, else the server answers 1001 and changes nothing.
        reserved: u64,
        /// The configuration.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `GetWindowListWithTags` (29266): a connection's windows by their tags, front to back (44 samples; 60 bytes, both masks
    /// 0 and the on-screen flag 1 in every one). Connection id 0 asks for all windows, and any client may ask about any
    /// connection. A window is listed if any one bit of `any_set` is set in its first 64 tags and any one bit of `any_clear`
    /// is clear in them; a mask of 0 takes every window. Reply: [`GetWindowListWithTagsReply`](super::GetWindowListWithTagsReply).
    #[derive(Copy)]
    GetWindowListWithTags = 29266 {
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
    /// `RegisterColorSpace` (29853, session port): make the server know a serialized color space and name it (8 samples, one
    /// payload: the 3834-byte binary plist of an ICC profile, the same bytes [`recorded_color_space`](super::recorded_color_space) has for `0x7ba06ee3`).
    /// Complex, 56 bytes: one out-of-line descriptor, the NDR record and the byte count, which must be the descriptor's size.
    /// Reply: [`WordsReply`](crate::window::WordsReply) of one word, the identifier, which `CopyColorSpace` then takes from any client.
    #[derive(Eq)]
    RegisterColorSpace = 29853 {
        /// The color space.
        color_space: SerializedColorSpace as OutOfLine,
    }
}

request! {
    /// `GetKeyFocusProcess` (29339): which process has the keyboard (45 samples). Reply: [`WordsReply`](crate::window::WordsReply) of three words,
    /// the process serial number (high, low) and a one-byte boolean flag that is 1 in 41 of 45 replies and 0 in 4.
    GetKeyFocusProcess = 29339
}
request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): 24 bytes, no reply port (8 samples). Not understood beyond the name.
    EnsureSpaceSwitchToActiveProcess = 29650
}
request! {
    /// `DequeueHideOrShowServiceReq` (29448): take the next show or hide request for this process (10 samples). Reply:
    /// [`WordsReply`](crate::window::WordsReply) of four words: the operation (3 in 6 replies, 2 in 4; it is not the request's own operation word, which is 7
    /// where this one is 3), the request id, and the process serial number.
    DequeueHideOrShowServiceReq = 29448
}
request! {
    /// `IsCursorRegistered` (29329): whether a cursor name is registered (24 samples: `com.apple.coregraphics.Arrow`
    /// true in 16 and `com.apple.coregraphics.IBeam` in 4; `com.apple.cursor.34` false in 3 and true in 1). Reply: [`BoolReply`](crate::window::BoolReply).
    #[derive(Eq)]
    IsCursorRegistered = 29329 {
        /// The cursor's name.
        name: String as Name,
    }
}
request! {
    /// `SetRegisteredCursor` (29328): make a registered cursor the current one (70 samples, no reply port).
    #[derive(Eq)]
    SetRegisteredCursor = 29328 {
        /// The cursor's name.
        name: String as Name,
    }
}
/// `RegisterCursorImages` (29493, 3 samples and 1 in `goal27-mig-dock`): give a cursor a name, for [`SetRegisteredCursor`]
/// to use it by. A cursor that had the name is replaced. Complex: the pixels are out of line. The flags are the arguments of
/// `SLSRegisterCursorWithImages`.
///
/// Reply: [`RegisterCursorImagesReply`](super::RegisterCursorImagesReply), or status 1001 for an image that is not inside the
/// pixels.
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
    /// `ShowCursor` (29817, session port, one-way): undo one `HideCursor` of a connection, or all of them (6 samples, only in
    /// `goal27-mig-menu3`). The server counts a connection's hides. Its status is always 0.
    #[derive(Copy, Eq)]
    ShowCursor = 29817 {
        /// The connection. Nothing is done for 0 or one that does not exist.
        cid: ConnectionId,
        /// Whether to forget every hide, instead of one: true in every sample.
        force: bool,
    }
}
request! {
    /// `ObscureCursor` (29818, session port, 100 samples): hide the cursor until the pointer moves, as an app does while the user
    /// types. Reply: a status, 0 in every sample, 1001 for connection 0 and one that does not exist.
    #[derive(Copy, Eq)]
    ObscureCursor = 29818 {
        /// The connection that asks. Nothing is hidden for one that may not set the cursor.
        cid: ConnectionId,
    }
}
request! {
    /// `GetConnectionProperty` (29382): a connection property by name (11 samples, `ConnectionDefaultSpace`). Request: the
    /// connection id (the sender's own in 3 of 3) and the key. Reply: [`ArrayReply`](crate::session::ArrayReply) of the value as a binary plist, empty
    /// (not set) in 3 of 3.
    #[derive(Eq)]
    GetConnectionProperty = 29382 {
        /// The connection.
        cid: ConnectionId,
        /// The key.
        name: String as Name,
    }
}

request! {
    /// `SetConnectionProperty` (29381): set a connection property (9 samples: `suspendResume`, `SetsCursorInBackground`).
    /// The same layout as `SetWindowProperty` without the window: the key as an inline string, then the byte count of the value,
    /// a one-object binary plist, out of line. No reply port in any of its 38 recorded requests: it is never answered. The plist is kept as sent.
    #[derive(Eq)]
    SetConnectionProperty = 29381 {
        /// The connection: the sender's own id in 9 of 9.
        cid: ConnectionId,
        /// The key.
        key: String as Name,
        /// The value.
        plist: Plist as OutOfLine,
    }
}

request! {
    /// `GetPortStreamOutofline` (29317): fetch the connection's queued events (444 recorded calls, 209 with nothing to
    /// deliver), which WindowServer announced with a bare wakeup message on the connection's event port. Reply:
    /// [`ArrayReply`](crate::session::ArrayReply) whose out-of-line bytes are a stream of records, events and connection notifications, in
    /// [`event_stream`](super::event_stream)'s format (1 to 10 records per non-empty reply, at most 1720 bytes in `-3`). An
    /// empty stream is the answer for "nothing queued".
    GetPortStreamOutofline = 29317
}
request! {
    /// `GetRealtimeDisplayDataShmemPort` (29703, connection port): a memory entry with the realtime display data (1235
    /// samples). One word, `0x5b81c5c0` in all of them: the display id, which
    /// [`SetMenuBars`](crate::menu_bar::SetMenuBars) carries too. Reply: a port (`COPY_SEND`). The client maps
    /// 0x40 bytes of the page read-only ([`crate::shmem::Page::access`]); their contents are not known.
    #[derive(Copy)]
    GetRealtimeDisplayDataShmemPort = 29703 {
        /// The display.
        display: DisplayId,
    }
}
request! {
    /// `DisplayGetRefreshTiming` (30023): the display's refresh timing (1235 samples, always right after the call
    /// above, with the same word). Reply: [`WordsReply`](crate::window::WordsReply) of four words, `0 0 0x01fca055 0` in 56 of 56: a recorded
    /// constant, probably a refresh interval in nanoseconds (33.33 ms, 30 Hz, on the reference VM, which has no GPU).
    #[derive(Copy)]
    DisplayGetRefreshTiming = 30023 {
        /// The display.
        display: DisplayId,
    }
}
request! {
    /// `AcceleratorForDisplayNumber` (32005, session port): the graphics accelerator behind one unit of a display, asked once
    /// for each unit (40 samples). Reply: [`accelerator_reply`](super::accelerator_reply), or status 1007 for a display with no device and 1001 for a
    /// unit the device does not have.
    #[derive(Copy, Eq)]
    AcceleratorForDisplayNumber = 32005 {
        /// The display: the main one, `0x5b81c5c0`, and four others, `0x3f003d` to `0x3f0040`, in the samples.
        display: DisplayId,
        /// The unit, which Apple calls the display's device alias: 0 for the main display and 1 to 4 for the others.
        unit: u32,
    }
}
request! {
    /// `ReserveStructuralRegionIDRange` (29645): reserve a range of structural region ids (12 samples, 1000 = `0x3e8`).
    /// Reply: [`WordsReply`](crate::window::WordsReply) of two words, the first id as a `u64` (`0xfb3` in the sample).
    #[derive(Copy)]
    ReserveStructuralRegionIDRange = 29645 {
        /// How many ids to reserve.
        count: u32,
        /// Not understood: 0.
        zero: u32,
    }
}
request! {
    /// `StructuralRegionSetEventMask` (29598, 1089 samples, no reply port): a structural region's event mask, the region's
    /// `u64` id (low, high) and a 32-bit mask (`0x04400034` in the sample).
    #[derive(Copy)]
    StructuralRegionSetEventMask = 29598 {
        /// The region.
        id: StructuralRegionId,
        /// The events it receives.
        mask: EventMask,
    }
}
request! {
    /// `StructuralRegionSetClippedByWindow` (29599, 169 samples, no reply port): the region's id and a word that is 0 in
    /// every sample (presumably a window id, 0 for none).
    #[derive(Copy)]
    StructuralRegionSetClippedByWindow = 29599 {
        /// The region.
        id: StructuralRegionId,
        /// Presumably the window that clips it, 0 for none: 0 in every sample.
        window: WindowId,
    }
}
request! {
    /// `RemoveStructuralRegion` (29594, 1110 samples, no reply port): the region's id.
    #[derive(Copy)]
    RemoveStructuralRegion = 29594 {
        /// The region.
        id: StructuralRegionId,
    }
}
request! {
    /// `TrackingRegionSetIsEnabled` (29601, 1270 samples, no reply port): the region's id and an enable flag (1 in 750 of the
    /// 1270 requests, 0 in 520).
    #[derive(Copy)]
    TrackingRegionSetIsEnabled = 29601 {
        /// The region.
        id: StructuralRegionId,
        /// Whether it is enabled.
        enabled: bool,
    }
}

request! {
    /// `TrackingRegionSetForceConfig` (29602, no recording; the layout is from the client and the stub): what a trackpad with
    /// pressure sensing does while the pointer is in a tracking region. Reply: a status, which the client
    /// waits for without a time limit: 0, 1001 for a region that does not exist, 1010 for one of another process and 1000 for
    /// a configuration that is not [valid](PressureConfiguration::is_valid).
    #[derive(Eq)]
    TrackingRegionSetForceConfig = 29602 {
        /// The region.
        id: StructuralRegionId,
        /// The configuration. None removes the region's.
        configuration: PressureConfiguration as OutOfLine,
    }
}

request! {
    /// `AddStructuralRegionOfType` (29593, 1194 samples, no reply port): add a structural region (a hit-test or tracking area)
    /// to a window, with its shape out of line. Body: a kind (1 in the samples), the window, three words that are not decoded
    /// (the third is nonzero in some requests of the open-and-save panel service, which also names window 0), the region's byte
    /// count, a word that is 0 in the samples, and the region's id (`u64`, from [`ReserveStructuralRegionIDRange`]).
    #[derive(Eq)]
    AddStructuralRegionOfType = 29593 {
        /// The region type: 1 in the samples.
        kind: u32,
        /// The window it belongs to.
        wid: WindowId,
        /// The three words after the window, carried and sent back unchanged.
        undecoded: UndecodedWords<3>,
        /// The shape in window coordinates: the recorded shapes include the title bar's buttons at 7 6 to 61 22 and boxes starting
        /// at -4, and extend to 330 in a window whose frame was 326 wide at x=171, so they are not desktop coordinates.
        shape: Region<WindowLocal> as OutOfLine,
        /// The word after the byte count, 0 in the samples.
        after_count: u32,
        /// The id.
        id: StructuralRegionId,
    }
}

request! {
    /// `StructuralRegionSetShape` (29595, 89 samples, no reply port): replace a structural region's shape. Body: the id (`u64`)
    /// and the region's byte count; the region is out of line.
    #[derive(Eq)]
    StructuralRegionSetShape = 29595 {
        /// The id.
        id: StructuralRegionId,
        /// The new shape, in window coordinates.
        shape: Region<WindowLocal> as OutOfLine,
    }
}

request! {
    /// `SetKeyTranslationTable` (29426, 17 samples, no reply port): the keyboard's translation table, out of line: 5032 bytes
    /// in all 17 requests (`02 10 00 01 ec 00 00 00 08 ...`, the `uchr` data `UCKeyTranslate` reads, in the first 4096 bytes
    /// the dump keeps). Body: the byte count.
    #[derive(Eq)]
    SetKeyTranslationTable = 29426 {
        /// The table as sent.
        table: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `SetBackgroundEventMaskAndShape` (29253, 88 samples, no reply port): the events this connection wants from the whole
    /// screen (`SLSSetBackgroundEventMask`), with a shape out of line: none (no bytes) in 54 samples and a region in 34. Body: the
    /// mask, the shape's byte count and a word that is 1 in 54 requests, every one with a shape among them, and 0 in 34 (not
    /// understood).
    #[derive(Eq)]
    SetBackgroundEventMaskAndShape = 29253 {
        /// The events it wants. An empty mask clears them.
        mask: EventMask,
        /// The shape. The recorded ones are the whole 1280x800 display, its left and right edges, and part of its top edge, one
        /// point wide: desktop points by the look of it, but with one display at the origin nothing rules out another unit.
        shape: Region<Unestablished> as OutOfLine,
        /// The word after the byte count, carried as sent.
        undecoded: UndecodedWords<1>,
    }
}

request! {
    /// `CopySpaces` (29524): the Space ids a mask selects (50 samples, mask `0x80007`).
    /// Reply: [`ArrayReply`](crate::session::ArrayReply) of `u64` ids, whose count is the number of ids: the one Space `1` on the reference VM.
    #[derive(Copy)]
    CopySpaces = 29524 {
        /// Which Spaces to report.
        mask: SpaceMask,
    }
}

request! {
    /// `CopySpacesForWindows` (29525): the Spaces that hold windows (42 samples). Request (complex, one out-of-line array of
    /// `u32` window ids): a mask (`0x10007` and `0x40007` in the samples) and the number of windows (1, equal to the array's
    /// size over four, rounded down, else `MIG_TYPE_ERROR`). Reply: [`ArrayReply`](crate::session::ArrayReply) of `u64` Space ids, whose count is the
    /// number of ids.
    #[derive(Eq)]
    CopySpacesForWindows = 29525 {
        /// Which Spaces to report.
        mask: SpaceMask,
        /// The windows.
        windows: Vec<WindowId> as OutOfLineList,
    }
}

request! {
    /// `CopySessionClientDictionary` (29016, service port): the session's description for a client (20 samples). Three words:
    /// the client's audit session id, its user id and a 0 that is not understood: (100006, 501, 0) in all 20 requests. Reply: [`ArrayReply`](crate::session::ArrayReply) of a binary plist, see [`session_dictionary`](super::session_dictionary).
    #[derive(Copy)]
    CopySessionClientDictionary = 29016 {
        /// The client's audit session id.
        audit_session: u32,
        /// The client's user id.
        uid: u32,
        /// Not understood: 0.
        zero: u32,
    }
}

request! {
    /// `SetAuxConn` (29351, 12 samples and 7 in `goal27-mig-dock`, no reply port): say that another connection belongs to
    /// the sender's application, such as the second one that Dock opens. The status is -600 for a process with no
    /// application, 1002 for a connection that does not exist or a process that is not the sender's, and 1010 if the
    /// connection belongs to another application.
    #[derive(Copy, Eq)]
    SetAuxConn = 29351 {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The other connection.
        cid: ConnectionId,
    }
}

request! {
    /// `RegisterForKey` (29344, 4 samples in `goal27-mig-dock`): become the process that a special key is for, or stop being
    /// it. Reply: a status, -600 for a process with no application, -50 for a key past [`SpecialKey::LAST`], 1010 for a
    /// process that is not the sender's or does not have the key it gives back, and 1011 for a key that another process has.
    #[derive(Copy, Eq)]
    RegisterForKey = 29344 {
        /// The sender's process serial number.
        psn: ProcessSerialNumber,
        /// The key: Dock registers for 1 and 2.
        key: SpecialKey,
        /// Whether to register, true in every sample, or to give the key back.
        register: bool,
    }
}

request! {
    /// `SetGlobalHotKeyOperatingMode` (29410, 2 samples in `goal27-mig-dock`): which hot keys work while this connection
    /// says so. Dock sends 2 when the app switcher opens and 0 when it closes. Reply: a status, 0.
    #[derive(Copy, Eq)]
    SetGlobalHotKeyOperatingMode = 29410 {
        /// The mode.
        mode: HotKeyMode,
    }
}

request! {
    /// `ExitSpecialKeyMode` (29348, 1 sample in `goal27-mig-dock`, no reply port): end the mode a special key is in. Dock
    /// sends it when the app switcher closes. The status is 0 whatever the server makes of it.
    #[derive(Copy, Eq)]
    ExitSpecialKeyMode = 29348 {
        /// The key, or [`SpecialKey::ANY`], as in the sample.
        key: SpecialKey,
    }
}

request! {
    /// `SetEventCapture` (29255, 1 sample in `goal27-mig-dock`, no reply port): send events to this connection, whatever
    /// window they are for. The app switcher sends it. The status is 1001 for a window that does not exist and 1014 while
    /// another connection has an exclusive capture.
    #[derive(Copy, Eq)]
    SetEventCapture = 29255 {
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
    /// `GetCursorScale` (29335, 3 samples and 1 in `goal27-mig-dock`): how much larger than normal the user has made the
    /// cursor. Reply: [`GetCursorScaleReply`](super::GetCursorScaleReply).
    GetCursorScale = 29335
}
