//! The connection-level routines a client calls around its windows: event coalescing, update batching, hot keys,
//! connection properties, cursors, show/hide requests between processes, color spaces and the display seed.
//!
//! Layouts are from the Big Sur recordings (`goal27-mig-paired-3` and `-nohost`, decoded with
//! `harness/macos-probe/mig-samples.py`). Each type says what is understood and what is a recorded constant, with
//! the number of samples. A request that the recordings show without a reply port (header bits `0x1100`) gets no
//! reply from the server whatever this module could build: the relay passes a zero token.

use bitflags::bitflags;
use sugarplum_models::{
    ColorSpaceId, ConnectionId, DisplayChangedSeed, DisplayId, EventFlags, EventMask, MessageId,
    PortHandle, ProcessSerialNumber, ReturnCode, SessionId, SpaceMask, StructuralRegionId,
    SymbolicHotKey, UpdateSeed, VirtualKeycode, WindowId, WindowLocal, WindowTags,
};

use crate::body::{BodyReader, Field, List, Name, OutOfLine, OutOfLineList, Words};
use crate::macros::{calls, request};
use crate::message::{Disposition, Message, MessageBuilder, MigError};
use crate::region::{Region, Unestablished};
use crate::routine::{ReplyMessage, RequestMessage};
use crate::session::{ArrayReply, ArrayRoutine};
use crate::window::{BoolReply, WordsReply};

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

impl RequestMessage for ReenableUpdateForConnectionSync {
    const ID: MessageId = MessageId(29238);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let ([coalescing_port, semaphore], mut body) = BodyReader::with_ports(message)?;
        let seed = body.value()?;
        body.finish()?;
        Ok(Self {
            coalescing_port,
            semaphore,
            seed,
        })
    }

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::request(Self::ID)
            .port(self.coalescing_port, Disposition::MoveSend)
            .port(self.semaphore, Disposition::MoveSend)
            .ndr()
            .value(self.seed)
            .build()
    }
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
    /// Reply: [`BoolReply`], true in 12 of 12.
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
    /// (50 samples, two identifiers: `0x7ba06ee3` and `0xdf7d28d9`). Reply: [`ArrayReply`] of a binary plist (3834 and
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
    /// [`WordsReply`] of one word, the count.
    #[derive(Copy)]
    GetOnScreenWindowCount = 29268 {
        /// The connection, or 0 for all windows.
        cid: ConnectionId,
    }
}
request! {
    /// `IsSymbolicHotKeyEnabled` (29813, session port): whether a symbolic hot key is enabled (29 samples, ids `0xa4` and
    /// `0x3c`). Reply: [`WordsReply`] of one word: 1, or 0 for a disabled key and for an id above [`LAST_SYMBOLIC_HOT_KEY`].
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

/// The highest symbolic hot key id the stubs of the symbolic hot key routines know.
pub const LAST_SYMBOLIC_HOT_KEY: SymbolicHotKey = SymbolicHotKey(0xbd);

request! {
    /// `GetSymbolicHotKeyRepresentation` (29822, session port): what a symbolic hot key is pressed with (24 samples, all id
    /// `0xa4`). Reply: [`GetSymbolicHotKeyRepresentationReply`], or status 1007 alone for an id above
    /// [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Copy)]
    GetSymbolicHotKeyRepresentation = 29822 {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

/// What a symbolic hot key is pressed with. The meanings are read from the server's binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotKeyTrigger {
    /// A key.
    Key(KeyEquivalent),
    /// A mouse button: its three words, which are not understood.
    MouseButton([u32; 3]),
    /// Modifiers alone.
    Modifiers {
        /// Probably those that must be up.
        up: EventFlags,
        /// Probably those that must be down.
        down: EventFlags,
    },
}

impl HotKeyTrigger {
    /// The three words a representation has for it.
    fn words(self) -> [u32; 3] {
        match self {
            Self::Key(key) => [
                key.character.into(),
                key.key_code.0.into(),
                key.modifiers.bits(),
            ],
            Self::MouseButton(words) => words,
            Self::Modifiers { up, down } => [up.bits(), down.bits(), 0],
        }
    }

    /// Its words read as a key's: the character, the key code and the modifiers. They mean that for [`Key`](Self::Key) only,
    /// but [`GetSymbolicHotKeyValuesAndStates`] reads every kind so.
    #[must_use]
    pub fn as_key(self) -> KeyEquivalent {
        let [character, key_code, modifiers] = self.words();
        KeyEquivalent {
            character: character as u16,
            key_code: VirtualKeycode(key_code as u16),
            modifiers: EventFlags::from_bits_retain(modifiers),
        }
    }
}

/// How a symbolic hot key is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyRepresentation {
    /// What it is pressed with.
    pub trigger: HotKeyTrigger,
    /// A flags word, 8 for `0xa4`. Its meaning is not known.
    pub flags: u32,
}

/// The reply to [`GetSymbolicHotKeyRepresentation`], 88 bytes: a status of 0 and a 52-byte structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyRepresentationReply {
    /// The hot key asked about.
    pub hot_key: SymbolicHotKey,
    /// Its representation.
    pub representation: HotKeyRepresentation,
}

impl ReplyMessage for GetSymbolicHotKeyRepresentationReply {
    type Request = GetSymbolicHotKeyRepresentation;

    fn encode(&self) -> Vec<u8> {
        let HotKeyRepresentation { trigger, flags } = self.representation;
        let [first, second, third] = trigger.words();
        // The last word is 1 for a mouse button and 0 for the other kinds.
        let (kind, button) = match trigger {
            HotKeyTrigger::Key(_) => (1, 0),
            HotKeyTrigger::MouseButton(_) => (2, 1),
            HotKeyTrigger::Modifiers { .. } => (3, 0),
        };
        let words = [
            self.hot_key.0,
            first,
            second,
            third,
            0,
            0,
            0,
            0,
            0,
            0,
            flags,
            kind,
            button,
        ];
        ReplyMessage::encode(&WordsReply::<GetSymbolicHotKeyRepresentation, 13>::new(
            words,
        ))
    }
}

/// A key and the modifiers it is pressed with, as the hot key routines carry them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEquivalent {
    /// The character the key types, or [`Self::ANY_CHARACTER`]. The stubs read the low half of its word.
    pub character: u16,
    /// The key.
    pub key_code: VirtualKeycode,
    /// The modifiers, or [`Self::ANY_MODIFIERS`].
    pub modifiers: EventFlags,
}

impl KeyEquivalent {
    /// The character of a hot key that only its key code decides.
    pub const ANY_CHARACTER: u16 = 0xffff;
    /// The modifiers of a hot key that is pressed whatever modifiers are held.
    pub const ANY_MODIFIERS: EventFlags = EventFlags::from_bits_retain(u32::MAX);
}

/// The character, the key code and the modifiers, a word each.
impl Words for KeyEquivalent {
    const WORDS: usize = 3;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        Ok(Self {
            character: body.value::<u32>()? as u16,
            key_code: body.value()?,
            modifiers: body.value()?,
        })
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message
            .value(u32::from(self.character))
            .value(self.key_code)
            .value(self.modifiers)
    }
}

request! {
    /// `GetSymbolicHotKeyValue` (29811, session port): the key a symbolic hot key is pressed with (30 samples). Reply:
    /// [`GetSymbolicHotKeyValueReply`], or status 1007 for an id above [`LAST_SYMBOLIC_HOT_KEY`] and for a hot key that is not
    /// a key ([`HotKeyTrigger::Key`]).
    #[derive(Copy, Eq)]
    GetSymbolicHotKeyValue = 29811 {
        /// The hot key.
        hot_key: SymbolicHotKey,
    }
}

/// The reply to [`GetSymbolicHotKeyValue`], 48 bytes: a status of 0 and the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValueReply {
    /// The key.
    pub key: KeyEquivalent,
}

impl ReplyMessage for GetSymbolicHotKeyValueReply {
    type Request = GetSymbolicHotKeyValue;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetSymbolicHotKeyValue::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .value(self.key)
            .build()
    }
}

/// The most hot keys one [`GetSymbolicHotKeyValuesAndStates`] asks about: the stub takes a count up to `0x100`.
pub const MAX_ASKED_HOT_KEYS: usize = 0x100;

request! {
    /// `GetSymbolicHotKeyValuesAndStates` (29815, session port): the keys of several symbolic hot keys and whether each is
    /// enabled (12 samples of 15 ids). Reply: [`GetSymbolicHotKeyValuesAndStatesReply`], or status 1001 if any id is above
    /// [`LAST_SYMBOLIC_HOT_KEY`].
    #[derive(Eq)]
    GetSymbolicHotKeyValuesAndStates = 29815 {
        /// The hot keys.
        hot_keys: Vec<SymbolicHotKey> as List<MAX_ASKED_HOT_KEYS>,
    }
}

/// What [`GetSymbolicHotKeyValuesAndStates`] answers for one hot key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HotKeyState {
    /// The key it is pressed with.
    pub key: KeyEquivalent,
    /// Whether it is enabled.
    pub enabled: bool,
}

/// The reply to [`GetSymbolicHotKeyValuesAndStates`]: a status of 0 and four counted arrays, the characters, the key codes,
/// the modifiers and the states (52 bytes and 16 for each hot key).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetSymbolicHotKeyValuesAndStatesReply {
    /// The hot keys asked about, in the order of the request.
    pub hot_keys: Vec<HotKeyState>,
}

impl ReplyMessage for GetSymbolicHotKeyValuesAndStatesReply {
    type Request = GetSymbolicHotKeyValuesAndStates;

    fn encode(&self) -> Vec<u8> {
        let column = |word: fn(&HotKeyState) -> u32| -> Vec<u32> {
            self.hot_keys.iter().map(word).collect()
        };
        MessageBuilder::reply_to(GetSymbolicHotKeyValuesAndStates::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .list(&column(|state| state.key.character.into()))
            .list(&column(|state| state.key.key_code.0.into()))
            .list(&column(|state| state.key.modifiers.bits()))
            .list(&column(|state| state.enabled.into()))
            .build()
    }
}

/// The number a client gives a hot key of its own, by which it removes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HotKeyId(pub u64);

/// The number's low word, then its high.
impl Words for HotKeyId {
    const WORDS: usize = u64::WORDS;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.0)
    }
}

bitflags! {
    /// How [`SetHotKey`] sets a hot key. The meanings are read from the server's binary; the names are ours.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct HotKeyOptions: u32 {
        /// No other connection may ask for the key.
        const EXCLUSIVE = 0x1;
        /// Kept by the server and not understood.
        const UNDECODED = 0x2;
    }
}

impl Field for HotKeyOptions {
    fn from_word(word: u32) -> Self {
        Self::from_bits_retain(word)
    }
    fn word(self) -> u32 {
        self.bits()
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

impl SetHotKey {
    /// Whether the modifiers are ones a hot key can have: any at all, or some of Shift, Control, Option, Command, the numeric
    /// pad and Fn (`and ecx, 0xbe0000` in `__XSetHotKey`).
    #[must_use]
    pub const fn has_valid_modifiers(&self) -> bool {
        const ALLOWED: EventFlags = EventFlags::SHIFT
            .union(EventFlags::CONTROL)
            .union(EventFlags::ALTERNATE)
            .union(EventFlags::COMMAND)
            .union(EventFlags::NUMERIC_PAD)
            .union(EventFlags::SECONDARY_FN);
        let modifiers = self.key.modifiers;
        modifiers.bits() == KeyEquivalent::ANY_MODIFIERS.bits() || ALLOWED.contains(modifiers)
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
    /// `SetPressureConfigurationOverride` (29592, no reply port): what a trackpad with pressure sensing does while the app
    /// handles events (8 samples). The configuration, a property list, is out of line.
    #[derive(Eq)]
    SetPressureConfigurationOverride = 29592 {
        /// Must be 0, else the server answers 1001 and changes nothing.
        reserved: u64,
        /// The configuration as sent: a dictionary of `Version` and `Behaviors` in the samples, or nothing for none.
        configuration: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `GetWindowListWithTags` (29266): a connection's windows by their tags, front to back (44 samples; 60 bytes, both masks
    /// 0 and the on-screen flag 1 in every one). Connection id 0 asks for all windows, and any client may ask about any
    /// connection. A window is listed if any one bit of `any_set` is set in its first 64 tags and any one bit of `any_clear`
    /// is clear in them; a mask of 0 takes every window. Reply: [`GetWindowListWithTagsReply`].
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

/// The most windows the server lists in a [`GetWindowListWithTagsReply`], whatever the request's maximum.
pub const MAX_LISTED_WINDOWS: u32 = 1024;

/// The reply to [`GetWindowListWithTags`]: a status that is always 0, the number of windows, their ids inline and the number
/// again (44 bytes and 4 for each window).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GetWindowListWithTagsReply {
    /// The windows, front to back: at most [`MAX_LISTED_WINDOWS`].
    pub windows: Vec<WindowId>,
}

impl ReplyMessage for GetWindowListWithTagsReply {
    type Request = GetWindowListWithTags;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(GetWindowListWithTags::ID)
            .ndr()
            .value(ReturnCode::SUCCESS.0)
            .list(&self.windows)
            .value(self.windows.len() as u32)
            .build()
    }
}

request! {
    /// `RegisterColorSpace` (29853, session port): make the server know a serialized color space and name it (8 samples, one
    /// payload: the 3834-byte binary plist of an ICC profile, the same bytes [`recorded_color_space`] has for `0x7ba06ee3`).
    /// Complex, 56 bytes: one out-of-line descriptor, the NDR record and the byte count, which must be the descriptor's size.
    /// Reply: [`WordsReply`] of one word, the identifier, which `CopyColorSpace` then takes from any client.
    #[derive(Eq)]
    RegisterColorSpace = 29853 {
        /// The color space, as the property list the client serialized it into.
        plist: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `GetKeyFocusProcess` (29339): which process has the keyboard (45 samples). Reply: [`WordsReply`] of three words,
    /// the process serial number (high, low) and a one-byte boolean flag that is 1 in 41 of 45 replies and 0 in 4.
    GetKeyFocusProcess = 29339
}
request! {
    /// `EnsureSpaceSwitchToActiveProcess` (29650): 24 bytes, no reply port (8 samples). Not understood beyond the name.
    EnsureSpaceSwitchToActiveProcess = 29650
}
request! {
    /// `DequeueHideOrShowServiceReq` (29448): take the next show or hide request for this process (10 samples). Reply:
    /// [`WordsReply`] of four words: the operation (3 in 6 replies, 2 in 4; it is not the request's own operation word, which is 7
    /// where this one is 3), the request id, and the process serial number.
    DequeueHideOrShowServiceReq = 29448
}
request! {
    /// `IsCursorRegistered` (29329): whether a cursor name is registered (24 samples: `com.apple.coregraphics.Arrow`
    /// true in 16 and `com.apple.coregraphics.IBeam` in 4; `com.apple.cursor.34` false in 3 and true in 1). Reply: [`BoolReply`].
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
    /// `GetConnectionProperty` (29382): a connection property by name (11 samples, `ConnectionDefaultSpace`). Request: the
    /// connection id (the sender's own in 3 of 3) and the key. Reply: [`ArrayReply`] of the value as a binary plist, empty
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
        /// The value, as the plist bytes.
        plist: Vec<u8> as OutOfLine,
    }
}

request! {
    /// `GetPortStreamOutofline` (29317): fetch the connection's queued events (444 recorded calls, 209 with nothing to
    /// deliver), which WindowServer announced with a bare wakeup message on the connection's event port. Reply:
    /// [`ArrayReply`] whose out-of-line bytes are a stream of records, events and connection notifications, in
    /// [`crate::event_stream`]'s format (1 to 10 records per non-empty reply, at most 1720 bytes in `-3`). An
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
    /// above, with the same word). Reply: [`WordsReply`] of four words, `0 0 0x01fca055 0` in 56 of 56: a recorded
    /// constant, probably a refresh interval in nanoseconds (33.33 ms, 30 Hz, on the reference VM, which has no GPU).
    #[derive(Copy)]
    DisplayGetRefreshTiming = 30023 {
        /// The display.
        display: DisplayId,
    }
}
request! {
    /// `AcceleratorForDisplayNumber` (32005, session port): the graphics accelerator behind one unit of a display, asked once
    /// for each unit (40 samples). Reply: [`accelerator_reply`], or status 1007 for a display with no device and 1001 for a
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
    /// Reply: [`WordsReply`] of two words, the first id as a `u64` (`0xfb3` in the sample).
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

/// Words of a request that are not understood: kept as sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UndecodedWords<const N: usize>(pub [u32; N]);

impl<const N: usize> Words for UndecodedWords<N> {
    const WORDS: usize = N;
    fn read(body: &mut BodyReader<'_>) -> Result<Self, MigError> {
        body.value().map(Self)
    }
    fn write(self, message: MessageBuilder) -> MessageBuilder {
        message.value(self.0)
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
    /// Reply: [`ArrayReply`] of `u64` ids, whose count is the number of ids: the one Space `1` on the reference VM.
    #[derive(Copy)]
    CopySpaces = 29524 {
        /// Which Spaces to report.
        mask: SpaceMask,
    }
}

request! {
    /// `CopySpacesForWindows` (29525): the Spaces that hold windows (42 samples). Request (complex, one out-of-line array of
    /// `u32` window ids): a mask (`0x10007` and `0x40007` in the samples) and the number of windows (1, equal to the array's
    /// size over four, rounded down, else `MIG_TYPE_ERROR`). Reply: [`ArrayReply`] of `u64` Space ids, whose count is the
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
    /// the client's audit session id, its user id and a 0 that is not understood: (100006, 501, 0) in all 20 requests. Reply: [`ArrayReply`] of a binary plist, see [`session_dictionary`].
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

/// The user the server runs as, which the session dictionary names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionUser {
    /// The primary group id.
    pub gid: u32,
    /// The login name.
    pub short_name: String,
    /// The full name, or empty.
    pub long_name: String,
}

/// The reply plist of [`CopySessionClientDictionary`]: a dictionary with the keys and types of the recording, in the order the recorded file stores them (a dictionary has
/// no order a reader may rely on). The
/// values are the server's: the console is ours, the session id is [`SessionId::CONSOLE`], the security session and audit
/// ids and the user id are the request's, the group and names are `user`'s (the long name falls back to the short one),
/// login is done, and neither safe boot nor safe login is on.
#[must_use]
pub fn session_dictionary(request: &CopySessionClientDictionary, user: &SessionUser) -> Vec<u8> {
    use crate::plist::{Dictionary, Value, write};
    let long_name = if user.long_name.is_empty() {
        &user.short_name
    } else {
        &user.long_name
    };
    let entries: Dictionary = [
        ("kCGSSessionOnConsoleKey", Value::from(true)),
        ("kCGSSessionIDKey", Value::from(SessionId::CONSOLE.0)),
        ("kSCSecuritySessionID", Value::from(request.audit_session)),
        ("kCGSSessionAuditIDKey", Value::from(request.audit_session)),
        ("kCGSSessionUserIDKey", Value::from(request.uid)),
        ("kCGSSessionGroupIDKey", Value::from(user.gid)),
        (
            "kCGSSessionUserNameKey",
            Value::from(user.short_name.as_str()),
        ),
        // This key and the next really are spelled `kCGSession...`, without the second S.
        ("kCGSessionLongUserNameKey", Value::from(long_name.as_str())),
        ("kCGSessionLoginDoneKey", Value::from(true)),
        ("kCGSSessionSystemSafeBoot", Value::from(false)),
        ("kCGSSessionLoginwindowSafeLogin", Value::from(false)),
    ]
    .into_iter()
    .collect();
    write(&Value::from(entries))
}

/// The recorded `CopyColorSpace` replies: the plist of `0x7ba06ee3` (3834 bytes) and of `0xdf7d28d9` (61 bytes), from
/// the Big Sur reference VM. Recorded constants; the identifiers are `CGColorSpaceGetIdentifier` values.
#[must_use]
pub const fn recorded_color_space(id: ColorSpaceId) -> Option<&'static [u8]> {
    match id.0 {
        0x7ba0_6ee3 => Some(include_bytes!("recorded/color-space-7ba06ee3.plist")),
        0xdf7d_28d9 => Some(include_bytes!("recorded/color-space-df7d28d9.plist")),
        _ => None,
    }
}

/// The color space identifiers of the recording, in the order of the table above.
pub const RECORDED_COLOR_SPACES: [ColorSpaceId; 2] =
    [ColorSpaceId(0x7ba0_6ee3), ColorSpaceId(0xdf7d_28d9)];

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
        ShowCursor(ShowCursor),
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
        KeyTable(SetKeyTranslationTable),
        BackgroundMask(SetBackgroundEventMaskAndShape),
        Spaces(CopySpaces),
        SpacesForWindows(CopySpacesForWindows),
        SessionDictionary(CopySessionClientDictionary),
    }
}

/// The reply to [`GetRealtimeDisplayDataShmemPort`]: complex with one port (`COPY_SEND`) and no body, 40 bytes.
#[must_use]
pub fn display_data_port_reply(port: PortHandle) -> Vec<u8> {
    MessageBuilder::reply_to(GetRealtimeDisplayDataShmemPort::ID)
        .port(port, Disposition::CopySend)
        .build()
}

/// The server's number for a graphics accelerator (`CGXDisplayAcceleratorID`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AcceleratorId(pub u32);

/// The reply to [`AcceleratorForDisplayNumber`] that there is no accelerator, 52 bytes: complex with one null port
/// (`COPY_SEND`), then the accelerator's id.
///
/// The id is the accelerator's own number, not the request's unit: for a framebuffer without a GPU both come from one
/// counter, so they are equal in every sample.
#[must_use]
pub fn accelerator_reply(id: AcceleratorId) -> Vec<u8> {
    MessageBuilder::reply_to(AcceleratorForDisplayNumber::ID)
        .port(PortHandle::NULL, Disposition::CopySend)
        .ndr()
        .value(id.0)
        .build()
}

/// The reply to [`GetKeyFocusProcess`] and [`DequeueHideOrShowServiceReq`] and the like, built from a process serial number.
#[must_use]
pub fn key_focus_reply(psn: ProcessSerialNumber, has_focus: bool) -> Vec<u8> {
    ReplyMessage::encode(&WordsReply::<GetKeyFocusProcess, 3>::new([
        psn.high,
        psn.low,
        u32::from(has_focus),
    ]))
}

/// A boolean reply for the request `R`.
#[must_use]
pub fn bool_reply<R: RequestMessage>(value: bool) -> Vec<u8> {
    ReplyMessage::encode(&BoolReply::<R>::new(value))
}

/// An array reply for the request `R`.
#[must_use]
pub fn array_reply<R: ArrayRoutine>(bytes: Vec<u8>) -> Vec<u8> {
    ReplyMessage::encode(&ArrayReply::<R>::new(bytes))
}

// The count is the number of `u64` ids: 1 for 8 bytes in 50 of 50 replies.
impl ArrayRoutine for CopySpaces {
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the number of `u64` ids: 1 for 8 bytes in 38 of 42 replies, 0 for none in 4.
impl ArrayRoutine for CopySpacesForWindows {
    const BYTES_PER_COUNT: usize = size_of::<u64>();
}
// The count is the byte length: 3834 in 34 replies, 61 in 16.
impl ArrayRoutine for CopyColorSpace {
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length: 427 in 20 of 20 replies.
impl ArrayRoutine for CopySessionClientDictionary {
    const BYTES_PER_COUNT: usize = 1;
}
// The count is the byte length in all 1777 replies, 936 of them not empty.
impl ArrayRoutine for GetPortStreamOutofline {
    const BYTES_PER_COUNT: usize = 1;
}
// 0 for an empty array in 11 of 11 replies, which does not show the unit. Bytes, as for the other property lists.
impl ArrayRoutine for GetConnectionProperty {
    const BYTES_PER_COUNT: usize = 1;
}

impl crate::window::WordsRoutine for GetOnScreenWindowCount {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetSymbolicHotKeyRepresentation {
    const REPLY_WORDS: usize = 13;
}
impl crate::window::WordsRoutine for IsSymbolicHotKeyEnabled {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for RegisterColorSpace {
    const REPLY_WORDS: usize = 1;
}
impl crate::window::WordsRoutine for GetKeyFocusProcess {
    const REPLY_WORDS: usize = 3;
}
impl crate::window::WordsRoutine for DequeueHideOrShowServiceReq {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for DisplayGetRefreshTiming {
    const REPLY_WORDS: usize = 4;
}
impl crate::window::WordsRoutine for ReserveStructuralRegionIDRange {
    const REPLY_WORDS: usize = 2;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Control-F4, which Calculator asks for while a menu is open.
    const CONTROL_F4: KeyEquivalent = KeyEquivalent {
        character: KeyEquivalent::ANY_CHARACTER,
        key_code: VirtualKeycode(0x76),
        modifiers: EventFlags::CONTROL,
    };

    /// The words of a reply after the NDR record.
    fn words(reply: &[u8]) -> Vec<u32> {
        let (words, rest) = Message::parse(reply).unwrap().body[8..].as_chunks();
        assert!(rest.is_empty());
        words.iter().map(|&word| u32::from_le_bytes(word)).collect()
    }

    #[test]
    fn a_reenable_request_keeps_its_two_ports_apart() {
        let request = ReenableUpdateForConnectionSync {
            coalescing_port: PortHandle(4),
            semaphore: PortHandle(7),
            seed: UpdateSeed(0x25),
        };
        let bytes = RequestMessage::encode(&request);
        assert_eq!(bytes.len(), 64);
        let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
        assert_eq!((word(28), word(40), word(60)), (4, 7, 0x25));
        let message = Message::parse(&bytes).unwrap();
        assert_eq!(
            ReenableUpdateForConnectionSync::decode(&message),
            Ok(request)
        );
    }

    #[test]
    fn a_hot_keys_value_is_a_character_a_key_and_modifiers() {
        // The recorded reply for `0x32`: Control-Command-Space.
        let key = KeyEquivalent {
            character: 0x20,
            key_code: VirtualKeycode(0x31),
            modifiers: EventFlags::CONTROL | EventFlags::COMMAND,
        };
        let reply = ReplyMessage::encode(&GetSymbolicHotKeyValueReply { key });
        assert_eq!(reply.len(), 48);
        assert_eq!(words(&reply), [0, 0x20, 0x31, 0x14_0000]);
    }

    #[test]
    fn any_hot_keys_words_are_read_as_a_key() {
        assert_eq!(HotKeyTrigger::Key(CONTROL_F4).as_key(), CONTROL_F4);
        // The recorded `0xa4`, whose character is the low half of the modifiers that must be up.
        let modifiers = HotKeyTrigger::Modifiers {
            up: EventFlags::from_bits_retain(0xfffb_ffff),
            down: EventFlags::CONTROL,
        };
        let read = KeyEquivalent {
            character: 0xffff,
            key_code: VirtualKeycode(0),
            modifiers: EventFlags::empty(),
        };
        assert_eq!(modifiers.as_key(), read);
    }

    #[test]
    fn no_accelerator_is_a_null_port_and_an_id() {
        // The recorded reply for unit 2, but for its reply port's name.
        let want = [52, 0, 0, 0, 32105, 1, 0, 0, 0x13_0000, 0, 1, 2];
        let reply = accelerator_reply(AcceleratorId(2));
        let words: Vec<_> = reply
            .as_chunks()
            .0
            .iter()
            .map(|&word| u32::from_le_bytes(word))
            .collect();
        // The first word has the disposition of the reply port, which the relay fills in.
        assert_eq!(words[1..], want);
        assert!(Message::parse(&reply).unwrap().header.complex());
    }

    #[test]
    fn hot_key_values_and_states_are_four_arrays() {
        let hot_keys = [true, false]
            .map(|enabled| HotKeyState {
                key: CONTROL_F4,
                enabled,
            })
            .to_vec();
        let reply = ReplyMessage::encode(&GetSymbolicHotKeyValuesAndStatesReply { hot_keys });
        assert_eq!(reply.len(), 52 + 2 * 16);
        let (control, any) = (0x4_0000, 0xffff);
        assert_eq!(
            words(&reply),
            [0, 2, any, any, 2, 0x76, 0x76, 2, control, control, 2, 1, 0]
        );
        let none = GetSymbolicHotKeyValuesAndStatesReply {
            hot_keys: Vec::new(),
        };
        assert_eq!(words(&ReplyMessage::encode(&none)), [0; 5]);
    }

    #[test]
    fn a_hot_key_takes_the_modifiers_of_the_stubs_mask() {
        let valid = |modifiers| {
            let modifiers = EventFlags::from_bits_retain(modifiers);
            SetHotKey {
                id: HotKeyId(4),
                key: KeyEquivalent {
                    modifiers,
                    ..CONTROL_F4
                },
                options: HotKeyOptions::empty(),
            }
            .has_valid_modifiers()
        };
        for modifiers in [0, 0x4_0000, 0xbe_0000, u32::MAX] {
            assert!(valid(modifiers), "{modifiers:#x}");
        }
        // Caps Lock, the Help key's bit and a side's bit.
        for modifiers in [0x1_0000, 0x40_0000, 0x4_0001] {
            assert!(!valid(modifiers), "{modifiers:#x}");
        }
    }
}
