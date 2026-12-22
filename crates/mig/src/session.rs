//! The routines every client calls after it has a connection, and the session-wide ones every client calls.
//!
//! Layouts come from the Big Sur recording (`goal27-mig-paired` and `-2`, hex of every message WindowServer
//! received and built; decode them with `harness/macos-probe/mig-samples.py`) and the disassembly of the
//! server stubs in SkyLight 20G1443. Each type says which fields are understood and how that is known, and which
//! are recorded constants with the number of samples. Notification numbers, masks and options are carried as
//! typed words and not decoded: what they mean is not known.

use sugarplum_models::{
    DesktopRect, DockOrientation, DockReason, MessageId, Pid, PortHandle, ProcessSerialNumber,
    ReturnCode,
};
use zerocopy::little_endian::{F32, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use crate::message::{Disposition, Message, MessageBuilder, MigError, NdrRecord, status_reply};
use crate::routine::{ReplyMessage, RequestMessage};

/// Read a fixed body from the start of a message's body.
fn fixed<'a, T: FromBytes + KnownLayout + Immutable>(
    message: &Message<'a>,
) -> Result<(T, &'a [u8]), MigError> {
    T::read_from_prefix(message.body).map_err(|_| MigError::BadArguments)
}

/// A word the client sends or the server answers that is carried as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Word(pub u32);

/// A notification or event kind number in an interest list: Big Sur's own numbering, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NotifyKind(pub u32);

/// The fields of the interest-list requests that name no process: `NDR`, then the list as a count and words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ListHead {
    ndr: NdrRecord,
    count: U32,
}
const _: () = assert!(size_of::<ListHead>() == 12);

/// A request with no arguments, which is a bare 24-byte header.
macro_rules! no_arguments {
    ($(#[$doc:meta])* $name:ident = $id:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name;

        impl RequestMessage for $name {
            const ID: MessageId = MessageId($id);

            fn decode(_: &Message<'_>) -> Result<Self, MigError> {
                Ok(Self)
            }

            fn encode(&self) -> Vec<u8> {
                MessageBuilder::request(Self::ID).build()
            }
        }
    };
}

// ---------------------------------------------------------------- interests, stored on the connection

/// `SetProcessNotifyInterests` (29578): the notification kinds this client wants for its process.
///
/// Request (simple): NDR, one `u32` option, the count, then the kinds. 18 to 26 kinds in 192 recorded
/// requests; the kinds are Big Sur's numbers and not decoded. The option was 0 in 68 of them and 2 in 124, and is not
/// understood. Reply: a bare status, 36 bytes ([`StatusReply`]). The recordings have no `rep` for it
/// (the stub probably leaves through a tail jump), but the requests carry a reply port (remote disposition 0x12), the
/// table gives it `max_reply_size` 36, and `_XSetProcessNotifyInterests` stores a return code and the NDR record in the
/// reply on every path out and never returns `MIG_NO_REPLY` (0xfffffecf appears in no `_X` stub, only in `_CGXHandleMessage`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetProcessNotifyInterests {
    /// Not understood: 0 or 2 in the recordings.
    pub option: Word,
    /// The kinds, in the order sent.
    pub kinds: Vec<NotifyKind>,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ProcessInterestsHead {
    ndr: NdrRecord,
    option: U32,
    count: U32,
}
const _: () = assert!(size_of::<ProcessInterestsHead>() == 16);

impl RequestMessage for SetProcessNotifyInterests {
    const ID: MessageId = MessageId(29578);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (head, rest) = fixed::<ProcessInterestsHead>(message)?;
        let kinds = words(rest, head.count.get() as usize)?;
        Ok(Self {
            option: Word(head.option.get()),
            kinds: kinds.into_iter().map(NotifyKind).collect(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let head = ProcessInterestsHead {
            ndr: NdrRecord::LITTLE_ENDIAN,
            option: self.option.0.into(),
            count: (self.kinds.len() as u32).into(),
        };
        let kinds: Vec<U32> = self.kinds.iter().map(|kind| U32::new(kind.0)).collect();
        MessageBuilder::request(Self::ID)
            .fixed(&head)
            .body(kinds.as_bytes())
            .build()
    }
}

/// `count` words that must fill `rest` exactly.
fn words(rest: &[u8], count: usize) -> Result<Vec<u32>, MigError> {
    if rest.len() != count * size_of::<U32>() {
        return Err(MigError::BadArguments);
    }
    Ok(rest
        .as_chunks::<{ size_of::<U32>() }>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect())
}

/// `SetConnectionNotifyInterests` (29579): the notification kinds this connection wants.
///
/// Request (simple): NDR, the count, then the kinds: 1 to 24 kinds in 179 recorded requests, the same lists
/// growing one kind at a time. Reply: a status, 0 in 179 of 179.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetConnectionNotifyInterests {
    /// The kinds, in the order sent.
    pub kinds: Vec<NotifyKind>,
}

impl RequestMessage for SetConnectionNotifyInterests {
    const ID: MessageId = MessageId(29579);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (head, rest) = fixed::<ListHead>(message)?;
        let kinds = words(rest, head.count.get() as usize)?;
        Ok(Self {
            kinds: kinds.into_iter().map(NotifyKind).collect(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let head = ListHead {
            ndr: NdrRecord::LITTLE_ENDIAN,
            count: (self.kinds.len() as u32).into(),
        };
        let kinds: Vec<U32> = self.kinds.iter().map(|kind| U32::new(kind.0)).collect();
        MessageBuilder::request(Self::ID)
            .fixed(&head)
            .body(kinds.as_bytes())
            .build()
    }
}

/// The reply of a routine that returns only its status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusReply<R>(pub ReturnCode, std::marker::PhantomData<R>);

impl<R> StatusReply<R> {
    /// A reply with this status.
    #[must_use]
    pub const fn new(code: ReturnCode) -> Self {
        Self(code, std::marker::PhantomData)
    }

    /// The reply for success.
    #[must_use]
    pub const fn success() -> Self {
        Self::new(ReturnCode::SUCCESS)
    }
}

impl<R: RequestMessage> ReplyMessage for StatusReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        status_reply(R::ID, self.0)
    }
}

/// `SetGestureEventSubmask` (29451): which gesture events this connection wants, as a 64-bit mask.
///
/// Request (simple, 40 bytes): NDR and the mask as one little-endian `u64`: 954 recorded requests, the high word
/// 0, `0x20000000`, `0x60000000`, `0x60000001`, `0x68000001` or `0x68000081` and the low word 0 to `0x410120`. The mask is
/// carried, not decoded.
/// No reply port in any of its 954 recorded requests: it is never answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetGestureEventSubmask {
    /// The submask.
    pub mask: GestureMask,
}

/// A gesture event mask: bits of Big Sur's gesture event types, not decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GestureMask(pub u64);

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct MaskBody {
    ndr: NdrRecord,
    mask: U64,
}
const _: () = assert!(size_of::<MaskBody>() == 16);

impl RequestMessage for SetGestureEventSubmask {
    const ID: MessageId = MessageId(29451);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) = fixed::<MaskBody>(message)?;
        Ok(Self {
            mask: GestureMask(body.mask.get()),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = MaskBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            mask: self.mask.0.into(),
        };
        MessageBuilder::request(Self::ID).fixed(&body).build()
    }
}

/// The request body that names a process and holds two words.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct PsnBody {
    ndr: NdrRecord,
    psn_high: U32,
    psn_low: U32,
    first: U32,
    second: U32,
}
const _: () = assert!(size_of::<PsnBody>() == 24);

/// `SetNotifications` (29319): change the notification bits of this connection for one process.
///
/// Request (simple, 48 bytes): NDR, a process serial number, the bits to set and the bits to clear. The stub
/// computes `new = (set & 0x24d01e) | ((!clear | 0xffdb2fe1) & old)` over the connection's word (disassembly of
/// `_XSetNotifications`) and replies with the new word. The word starts as `0x10`, which the first recorded
/// reply shows (set `0xd000` gave `0xd010`); all 47 recorded replies agree with the formula. What the bits mean is
/// not known. An unknown process gets status -600 (`procNotFound`), a process of another connection -50.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotifications {
    /// The process.
    pub psn: ProcessSerialNumber,
    /// Bits to set, masked to the ones the stub allows.
    pub set: Word,
    /// Bits to clear.
    pub clear: Word,
}

impl RequestMessage for SetNotifications {
    const ID: MessageId = MessageId(29319);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) = fixed::<PsnBody>(message)?;
        Ok(Self {
            psn: ProcessSerialNumber {
                high: body.psn_high.get(),
                low: body.psn_low.get(),
            },
            set: Word(body.first.get()),
            clear: Word(body.second.get()),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = PsnBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            psn_high: self.psn.high.into(),
            psn_low: self.psn.low.into(),
            first: self.set.0.into(),
            second: self.clear.0.into(),
        };
        MessageBuilder::request(Self::ID).fixed(&body).build()
    }
}

impl SetNotifications {
    /// The word every connection starts with.
    pub const INITIAL: Word = Word(0x10);

    /// The connection's word after this request, as the stub computes it.
    #[must_use]
    pub const fn apply(&self, old: Word) -> Word {
        Word((self.set.0 & 0x24_d01e) | ((!self.clear.0 | 0xffdb_2fe1) & old.0))
    }
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct WordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U32,
}
const _: () = assert!(size_of::<WordBody>() == 16);

/// The reply to [`SetNotifications`] (40 bytes): the status and the connection's new word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetNotificationsReply {
    /// The status, 0 or an `OSStatus`.
    pub status: ReturnCode,
    /// The connection's word after the request.
    pub word: Word,
}

impl ReplyMessage for SetNotificationsReply {
    type Request = SetNotifications;

    fn encode(&self) -> Vec<u8> {
        if self.status != ReturnCode::SUCCESS {
            return status_reply(SetNotifications::ID, self.status);
        }
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: self.status.0.into(),
            value: self.word.0.into(),
        };
        MessageBuilder::reply_to(SetNotifications::ID)
            .fixed(&body)
            .build()
    }
}

/// The request body of the two connection notification switches: NDR and a flag word.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct FlagBody {
    ndr: NdrRecord,
    flag: U32,
}
const _: () = assert!(size_of::<FlagBody>() == 12);

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct BoolBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: u8,
    pad: [u8; 3],
}

const _: () = assert!(size_of::<BoolBody>() == 16);

/// A reply that holds a status and one boolean (40 bytes).
fn bool_reply(request: MessageId, value: bool) -> Vec<u8> {
    let body = BoolBody {
        ndr: NdrRecord::LITTLE_ENDIAN,
        ret_code: ReturnCode::SUCCESS.0.into(),
        value: u8::from(value),
        pad: [0; 3],
    };
    MessageBuilder::reply_to(request).fixed(&body).build()
}

macro_rules! switch_request {
    ($(#[$doc:meta])* $name:ident = $id:literal, $reply:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $name {
            /// The flag word: 1 in every recorded request.
            pub enable: Word,
        }

        impl RequestMessage for $name {
            const ID: MessageId = MessageId($id);

            fn decode(message: &Message<'_>) -> Result<Self, MigError> {
                let (body, _) = fixed::<FlagBody>(message)?;
                Ok(Self { enable: Word(body.flag.get()) })
            }

            fn encode(&self) -> Vec<u8> {
                let body = FlagBody { ndr: NdrRecord::LITTLE_ENDIAN, flag: self.enable.0.into() };
                MessageBuilder::request(Self::ID).fixed(&body).build()
            }
        }

        /// The reply: a status and a boolean (40 bytes), as described on the request.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub struct $reply {
            /// The boolean.
            pub value: bool,
        }

        impl ReplyMessage for $reply {
            type Request = $name;

            fn encode(&self) -> Vec<u8> {
                bool_reply($name::ID, self.value)
            }
        }
    };
}

switch_request! {
    /// `PackagesEnableConnectionWindowModificationNotifications` (29472): switch on notifications that a window
    /// of this connection was modified. The stub sets bit 1 of the connection's flag byte to the request's flag
    /// (byte at offset 32), and replies whether the connection's modification time (a `double`) is still zero: true
    /// until a window is modified, and 1 in 17 of 17 recorded replies. All 17 requests had flag 1.
    PackagesEnableConnectionWindowModificationNotifications = 29472,
    PackagesEnableConnectionWindowModificationNotificationsReply
}

switch_request! {
    /// `PackagesEnableConnectionOcclusionNotifications` (29470): switch on occlusion notifications for this
    /// connection. The stub sets bit 0 of the connection's flag byte to the request's flag, and replies whether the
    /// connection's occlusion state word is nonzero: false until a window is occluded, and 0 in 34 of 34 recorded
    /// replies. All 34 requests had flag 1.
    PackagesEnableConnectionOcclusionNotifications = 29470,
    PackagesEnableConnectionOcclusionNotificationsReply
}

// ---------------------------------------------------------------- processes

/// `CreateApplication` (29483): the client registers its process with the server.
///
/// Request (simple): NDR; a process serial number (high 0 in 9 of 9, low the number later calls use); words
/// `0x186a6`, `0x2030` and 3 (the same in 9 of 9; not understood); the client's pid (the stub compares it with the
/// connection's); a word 0; the application's name as a count including the NUL and the padded bytes; and three
/// trailing words (0, 0 and `0x10` in 9 of 9; not understood). Reply: a status, 0 in 9 of 9.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreateApplication {
    /// The number the client chose.
    pub psn: ProcessSerialNumber,
    /// The client's pid.
    pub pid: Pid,
    /// The name, as the client sends it.
    pub name: String,
    /// The three recorded constants before the pid.
    pub constants: [Word; 3],
    /// The three trailing words.
    pub trailer: [Word; 3],
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ApplicationHead {
    ndr: NdrRecord,
    psn_high: U32,
    psn_low: U32,
    constants: [U32; 3],
    pid: U32,
    zero: U32,
    count: U32,
}
const _: () = assert!(size_of::<ApplicationHead>() == 40);

impl CreateApplication {
    /// The stub refuses a name length (with its NUL) above `0x80`: `cmp 0x3c(request), 0x80; jbe` in `__XCreateApplication`;
    /// together with its size check the request is `0x4c` to `0xcc` bytes.
    const MAX_NAME: usize = 0x80;
}

impl RequestMessage for CreateApplication {
    const ID: MessageId = MessageId(29483);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (head, rest) = fixed::<ApplicationHead>(message)?;
        let count = head.count.get() as usize;
        let padded = count.next_multiple_of(4);
        if count > Self::MAX_NAME || rest.len() != padded + size_of::<[U32; 3]>() {
            return Err(MigError::BadArguments);
        }
        let (name, tail) = rest.split_at(padded);
        let name = &name[..count];
        let end = name
            .iter()
            .position(|&byte| byte == 0)
            .ok_or(MigError::BadArguments)?;
        let trailer = words(tail, 3)?;
        Ok(Self {
            psn: ProcessSerialNumber {
                high: head.psn_high.get(),
                low: head.psn_low.get(),
            },
            pid: Pid(head.pid.get()),
            name: String::from_utf8_lossy(&name[..end]).into_owned(),
            constants: head.constants.map(|word| Word(word.get())),
            trailer: [Word(trailer[0]), Word(trailer[1]), Word(trailer[2])],
        })
    }

    fn encode(&self) -> Vec<u8> {
        let mut name = self.name.as_bytes().to_vec();
        name.push(0);
        let head = ApplicationHead {
            ndr: NdrRecord::LITTLE_ENDIAN,
            psn_high: self.psn.high.into(),
            psn_low: self.psn.low.into(),
            constants: self.constants.map(|word| U32::new(word.0)),
            pid: self.pid.0.into(),
            zero: 0.into(),
            count: (name.len() as u32).into(),
        };
        name.resize(name.len().next_multiple_of(4), 0);
        let trailer = self.trailer.map(|word| U32::new(word.0));
        MessageBuilder::request(Self::ID)
            .fixed(&head)
            .body(&name)
            .fixed(&trailer)
            .build()
    }
}

/// `SetFrontProcess` (29318): make a process the front one.
///
/// Request (simple, 48 bytes): NDR, the process serial number (`CreateApplication`'s), a flags word and a signed
/// word that the stub passes to `_CPXSetFrontProcess` as the window number: both 0 in 10 of 10. Reply: a status,
/// 0 in 10 of 10; our server answers an unknown process number with -600 (`procNotFound`), which no recording shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetFrontProcess {
    /// The process.
    pub psn: ProcessSerialNumber,
    /// Options: the `_SLPSSetFrontProcessWithOptions` option bits, 0 in the recordings.
    pub options: Word,
    /// The window number, 0 in the recordings.
    pub window: Word,
}

impl RequestMessage for SetFrontProcess {
    const ID: MessageId = MessageId(29318);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) = fixed::<PsnBody>(message)?;
        Ok(Self {
            psn: ProcessSerialNumber {
                high: body.psn_high.get(),
                low: body.psn_low.get(),
            },
            options: Word(body.first.get()),
            window: Word(body.second.get()),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = PsnBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            psn_high: self.psn.high.into(),
            psn_low: self.psn.low.into(),
            first: self.options.0.into(),
            second: self.window.0.into(),
        };
        MessageBuilder::request(Self::ID).fixed(&body).build()
    }
}

// ---------------------------------------------------------------- questions answered from state

no_arguments! {
    /// `GetAppearanceTheme` (29376): the current appearance. Reply: [`GetAppearanceThemeReply`].
    GetAppearanceTheme = 29376
}

/// The reply to [`GetAppearanceTheme`] (40 bytes): a status and the theme number, 0 in 36 of 36 replies (light).
/// The Rust overlay's `SLSAppearanceThemeForEnvironment` answers 0 too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetAppearanceThemeReply {
    /// The theme.
    pub theme: Word,
}

impl ReplyMessage for GetAppearanceThemeReply {
    type Request = GetAppearanceTheme;

    fn encode(&self) -> Vec<u8> {
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.theme.0.into(),
        };
        MessageBuilder::reply_to(GetAppearanceTheme::ID)
            .fixed(&body)
            .build()
    }
}

no_arguments! {
    /// `GetSystemUIHasRTLDirection` (29641): whether the system UI is right to left.
    GetSystemUIHasRTLDirection = 29641
}

/// The reply to [`GetSystemUIHasRTLDirection`] (40 bytes): a status and a boolean, false in 8 of 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSystemUIHasRTLDirectionReply {
    /// Whether it is.
    pub rtl: bool,
}

impl ReplyMessage for GetSystemUIHasRTLDirectionReply {
    type Request = GetSystemUIHasRTLDirection;

    fn encode(&self) -> Vec<u8> {
        bool_reply(GetSystemUIHasRTLDirection::ID, self.rtl)
    }
}

no_arguments! {
    /// `ServerMightHaveAcceleration` (29588): whether the server may draw with a GPU.
    ServerMightHaveAcceleration = 29588
}

/// The reply to [`ServerMightHaveAcceleration`] (40 bytes): a status and a boolean, false in 6 of 6 on the
/// reference VM, which has no GPU. The Rust overlay's `SLSServerMightHaveAcceleration` answers 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerMightHaveAccelerationReply {
    /// Whether it may.
    pub accelerated: bool,
}

impl ReplyMessage for ServerMightHaveAccelerationReply {
    type Request = ServerMightHaveAcceleration;

    fn encode(&self) -> Vec<u8> {
        bool_reply(ServerMightHaveAcceleration::ID, self.accelerated)
    }
}

no_arguments! {
    /// `GetSpaceManagementMode` (29555): whether Spaces are managed per display.
    GetSpaceManagementMode = 29555
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct QwordBody {
    ndr: NdrRecord,
    ret_code: I32,
    value: U64,
}
const _: () = assert!(size_of::<QwordBody>() == 20);

/// The reply to [`GetSpaceManagementMode`] (44 bytes): a status and the mode as a `u64`, 1 in 17 of 17. The
/// Rust overlay's `SLSGetSpaceManagementMode` returns the same `u64`, from `protocol::spaces::MANAGEMENT_MODE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetSpaceManagementModeReply {
    /// The mode.
    pub mode: u64,
}

impl ReplyMessage for GetSpaceManagementModeReply {
    type Request = GetSpaceManagementMode;

    fn encode(&self) -> Vec<u8> {
        let body = QwordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.mode.into(),
        };
        MessageBuilder::reply_to(GetSpaceManagementMode::ID)
            .fixed(&body)
            .build()
    }
}

no_arguments! {
    /// `GetDockRectWithReason` (29447): where the Dock is and why. The client's `SLSGetDockRectWithOrientation`.
    GetDockRectWithReason = 29447
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DockBody {
    ndr: NdrRecord,
    ret_code: I32,
    rect: [F32; 4],
    reason: I32,
    orientation: I32,
}

const _: () = assert!(size_of::<DockBody>() == 36);

/// The reply to [`GetDockRectWithReason`] (60 bytes): a status, the rectangle as four `f32` (x, y, width,
/// height), the reason (5 in 17 of 17) and the orientation (2, the bottom, in 17 of 17). The order of the last
/// two is the one the overlay's `SLSGetDockRectWithOrientation` documents (reason, then orientation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetDockRectWithReasonReply {
    /// The Dock's bounds.
    pub rect: DesktopRect,
    /// Why it has them.
    pub reason: DockReason,
    /// Which edge it is on.
    pub orientation: DockOrientation,
}

impl ReplyMessage for GetDockRectWithReasonReply {
    type Request = GetDockRectWithReason;

    fn encode(&self) -> Vec<u8> {
        let rect = self.rect;
        let body = DockBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            rect: [
                F32::new(rect.origin.x as f32),
                F32::new(rect.origin.y as f32),
                F32::new(rect.size.width as f32),
                F32::new(rect.size.height as f32),
            ],
            reason: self.reason.0.into(),
            orientation: i32::from(self.orientation).into(),
        };
        MessageBuilder::reply_to(GetDockRectWithReason::ID)
            .fixed(&body)
            .build()
    }
}

// ---------------------------------------------------------------- session-wide queries

no_arguments! {
    /// `GetWindowServerTimebase` (29863): the server's `mach_timebase_info`.
    GetWindowServerTimebase = 29863
}

/// The reply to [`GetWindowServerTimebase`] (44 bytes): a status, then numerator and denominator, 1 and 1 in 10
/// of 10 (an Intel Mac's timebase).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetWindowServerTimebaseReply {
    /// `mach_timebase_info.numer`.
    pub numerator: u32,
    /// `mach_timebase_info.denom`.
    pub denominator: u32,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct TwoWordsBody {
    ndr: NdrRecord,
    ret_code: I32,
    first: U32,
    second: U32,
}
const _: () = assert!(size_of::<TwoWordsBody>() == 20);

impl ReplyMessage for GetWindowServerTimebaseReply {
    type Request = GetWindowServerTimebase;

    fn encode(&self) -> Vec<u8> {
        let body = TwoWordsBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            first: self.numerator.into(),
            second: self.denominator.into(),
        };
        MessageBuilder::reply_to(GetWindowServerTimebase::ID)
            .fixed(&body)
            .build()
    }
}

no_arguments! {
    /// `GetDebugOptions` (29803): the server's debug option bits.
    GetDebugOptions = 29803
}

/// The reply to [`GetDebugOptions`] (40 bytes): a status and the option word, 0 in 8 of 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetDebugOptionsReply {
    /// The option bits.
    pub options: Word,
}

impl ReplyMessage for GetDebugOptionsReply {
    type Request = GetDebugOptions;

    fn encode(&self) -> Vec<u8> {
        let body = WordBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            ret_code: ReturnCode::SUCCESS.0.into(),
            value: self.options.0.into(),
        };
        MessageBuilder::reply_to(GetDebugOptions::ID)
            .fixed(&body)
            .build()
    }
}

no_arguments! {
    /// `SessionDeathWatchPort` (29004): a port that dies when the session ends.
    SessionDeathWatchPort = 29004
}

/// The reply to [`SessionDeathWatchPort`] (40 bytes, complex): one port descriptor, `MAKE_SEND` in 8 of 8. Big
/// Sur's is a port of the session; the relay's session port dies with the relay, which ends the session here, so
/// that is what the server names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionDeathWatchPortReply {
    /// The port the client holds a send right to.
    pub port: PortHandle,
}

impl ReplyMessage for SessionDeathWatchPortReply {
    type Request = SessionDeathWatchPort;

    fn encode(&self) -> Vec<u8> {
        MessageBuilder::reply_to(SessionDeathWatchPort::ID)
            .port(self.port, Disposition::MakeSend)
            .build()
    }
}

no_arguments! {
    /// `GetDevices` (29655): the input devices, as a serialized list. Reply: [`ArrayReply`].
    GetDevices = 29655
}

/// A routine whose reply is an out-of-line array and a count ([`ArrayReply`]). Big Sur counts bytes in some of these
/// replies and elements in others, so each routine states its own unit.
pub trait ArrayRoutine: RequestMessage {
    /// How many bytes of the array one unit of the reply's count stands for: 1 where the count is the byte length, the size
    /// of an element where it is the number of elements.
    const BYTES_PER_COUNT: usize;
}

/// The reply of the routines that return an out-of-line array (56 bytes): one out-of-line descriptor, the NDR record and
/// the array's length in the routine's own unit ([`ArrayRoutine::BYTES_PER_COUNT`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrayReply<R> {
    /// The bytes, possibly none.
    pub bytes: Vec<u8>,
    request: std::marker::PhantomData<R>,
}

impl<R> ArrayReply<R> {
    /// A reply with these bytes.
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            request: std::marker::PhantomData,
        }
    }
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ArrayBody {
    ndr: NdrRecord,
    count: U32,
}
const _: () = assert!(size_of::<ArrayBody>() == 12);

impl<R: ArrayRoutine> ReplyMessage for ArrayReply<R> {
    type Request = R;

    fn encode(&self) -> Vec<u8> {
        let body = ArrayBody {
            ndr: NdrRecord::LITTLE_ENDIAN,
            count: ((self.bytes.len() / R::BYTES_PER_COUNT) as u32).into(),
        };
        MessageBuilder::reply_to(R::ID)
            .region(&self.bytes)
            .fixed(&body)
            .build()
    }
}

// The count is the byte length: 827 in 11 of 11 replies.
impl ArrayRoutine for GetDevices {
    const BYTES_PER_COUNT: usize = 1;
}

// The count is the byte length: 2534 in 43 replies, 0 in 2430.
impl ArrayRoutine for GetDisplaySystemState {
    const BYTES_PER_COUNT: usize = 1;
}

/// The serialized display system state of the Big Sur reference VM (one 1280x800 display with nine modes), as
/// `GetDisplaySystemState` answered it: 2534 bytes, identical in all 23 recorded replies whose region the dump kept (`rool` records of the
/// four recordings). It is a C++ archive of `CGSDisplaySystemState` written field by field without alignment, which
/// SkyLight's `get_current_display_system_state` decodes: a `u32`, the 64-bit seed (8 here, at byte 4), four `u32`s, a
/// display count at 0x20 and then the displays with their mode lists. Only the seed is understood well enough to
/// change; everything else is a recorded constant, which describes the reference VM's display and no other.
pub const RECORDED_DISPLAY_SYSTEM_STATE: &[u8] =
    include_bytes!("recorded/display-system-state.bin");

/// The byte offset of the seed in [`RECORDED_DISPLAY_SYSTEM_STATE`]: the state's `seed` field, which the client sends
/// back as its cached seed (the request's two words) and the server compares.
pub const DISPLAY_STATE_SEED_OFFSET: usize = 4;

/// The serialized state with `seed` in place of the recorded one.
#[must_use]
pub fn display_system_state(seed: u64) -> Vec<u8> {
    let mut state = RECORDED_DISPLAY_SYSTEM_STATE.to_vec();
    state[DISPLAY_STATE_SEED_OFFSET..DISPLAY_STATE_SEED_OFFSET + 8]
        .copy_from_slice(&seed.to_le_bytes());
    state
}

/// The input devices of the Big Sur reference VM as `GetDevices` answered it: a binary plist of 827 bytes, the reply to all
/// 11 requests (identical in the 6 whose region the dump kept), with `SLKeyboardDeviceIDs`, `SLMouseDeviceIDs`, `SLDefaultKeyboardID` and a
/// `SLDeviceDictionaries` entry per device (product, vendor, usage pairs). Recorded constant: it names a QEMU
/// keyboard and tablet.
pub const RECORDED_DEVICES: &[u8] = include_bytes!("recorded/devices.plist");

/// `GetDisplaySystemState` (32003): the display system's state, asked 2473 times in the four recordings.
///
/// Request (simple, 40 bytes): NDR and the 64-bit seed of the state the client has cached, as two words. SkyLight's
/// `get_current_display_system_state` sends `cached->seed` (0 when it has none; it is the value at wire offset 4 of
/// the state it decoded) and, in the recordings, the seed is 0 in 43 requests and 8 in the other 2430. Reply
/// ([`ArrayReply`], 56 bytes): complex with one out-of-line region and its byte count. Recorded: the 43 with seed 0 got
/// 2534 bytes (the serialized state, identical in the 23 whose region the dump kept), the other 2430 got address 0, size 0
/// and count 0, meaning "unchanged". The client's decode: a reply whose region is empty returns its cached state, which
/// is NULL when it has none, so with an empty answer it asks again on every use; a non-empty one is decoded as
/// u32, u64 seed, four u32 (one a bool), the display count at 0x20 and then each display with its modes (the recorded
/// reply is [`RECORDED_DISPLAY_SYSTEM_STATE`], served as it is apart from the seed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GetDisplaySystemState {
    /// The low word of the client's cached seed: 0 in 43 requests and 8 in 2430.
    pub first: Word,
    /// The high word: 0 in 2473 of 2473.
    pub second: Word,
}

#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct TwoWordsRequest {
    ndr: NdrRecord,
    first: U32,
    second: U32,
}
const _: () = assert!(size_of::<TwoWordsRequest>() == 16);

impl RequestMessage for GetDisplaySystemState {
    const ID: MessageId = MessageId(32003);

    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let (body, _) = fixed::<TwoWordsRequest>(message)?;
        Ok(Self {
            first: Word(body.first.get()),
            second: Word(body.second.get()),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let body = TwoWordsRequest {
            ndr: NdrRecord::LITTLE_ENDIAN,
            first: self.first.0.into(),
            second: self.second.0.into(),
        };
        MessageBuilder::request(Self::ID).fixed(&body).build()
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::PortKind;

    use super::*;
    use crate::message::encode_request;
    use crate::request::{Call, decode};

    use crate::connection::{CopySpaces, CopySpacesForWindows};

    /// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of
    /// each kernel-delivered message, Calculator's connection where a routine has one) and the replies it built.
    mod recorded {
        pub(super) const SET_CONNECTION_INTERESTS: [u8; 48] = [
            0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x88, 0x03, 0x00, 0x00, 0x8b, 0x03,
            0x00, 0x00, 0x8a, 0x03, 0x00, 0x00,
        ];
        pub(super) const SET_CONNECTION_INTERESTS_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x9b, 0x96, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xef, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const SET_PROCESS_INTERESTS: [u8; 112] = [
            0x12, 0x11, 0x00, 0x00, 0x70, 0x00, 0x00, 0x00, 0x8b, 0x96, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8a, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x12, 0x00, 0x00, 0x00, 0xc8, 0x00,
            0x00, 0x00, 0x67, 0x00, 0x00, 0x00, 0x66, 0x00, 0x00, 0x00, 0xe8, 0x05, 0x00, 0x00,
            0x6d, 0x00, 0x00, 0x00, 0x79, 0x00, 0x00, 0x00, 0x7c, 0x00, 0x00, 0x00, 0x28, 0x05,
            0x00, 0x00, 0x6e, 0x00, 0x00, 0x00, 0x76, 0x00, 0x00, 0x00, 0x2e, 0x01, 0x00, 0x00,
            0x73, 0x00, 0x00, 0x00, 0x2c, 0x03, 0x00, 0x00, 0x7a, 0x00, 0x00, 0x00, 0x6f, 0x00,
            0x00, 0x00, 0x2d, 0x03, 0x00, 0x00, 0x7b, 0x00, 0x00, 0x00, 0x64, 0x00, 0x00, 0x00,
        ];
        pub(super) const SET_NOTIFICATIONS: [u8; 48] = [
            0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x77, 0x98, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x87, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0x00, 0xd0,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const SET_NOTIFICATIONS_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x77, 0x98, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xeb, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0xd0, 0x00, 0x00,
        ];
        pub(super) const SET_GESTURE_SUBMASK: [u8; 40] = [
            0x00, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20,
        ];
        pub(super) const SET_GESTURE_SUBMASK_REPLY: [u8; 36] = [
            0x00, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6f, 0x73, 0x00, 0x00, 0xaa, 0xaa, 0xaa, 0xaa,
            0xaa, 0xaa, 0xaa, 0xaa, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const ENABLE_WINDOW_MODIFICATION: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x33, 0x43, 0x01, 0x00, 0x5b, 0x82,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x20, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const ENABLE_WINDOW_MODIFICATION_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x33, 0x43, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x84, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0xaa, 0xaa, 0xaa,
        ];
        pub(super) const ENABLE_OCCLUSION: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x37, 0x43, 0x01, 0x00, 0x5b, 0x82,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x1e, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const ENABLE_OCCLUSION_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x37, 0x43, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x82, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
        ];
        pub(super) const CREATE_APPLICATION: [u8; 88] = [
            0x12, 0x11, 0x00, 0x00, 0x58, 0x00, 0x00, 0x00, 0xbb, 0x96, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0xa6, 0x86,
            0x01, 0x00, 0x30, 0x20, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0xca, 0x03, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x0b, 0x00, 0x00, 0x00, 0x43, 0x61, 0x6c, 0x63, 0x75, 0x6c,
            0x61, 0x74, 0x6f, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x10, 0x00, 0x00, 0x00,
        ];
        pub(super) const CREATE_APPLICATION_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xbb, 0x96, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x8f, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const SET_FRONT_PROCESS: [u8; 48] = [
            0x12, 0x11, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x03, 0x96, 0x01, 0x00, 0x0f, 0x66,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x86, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x34, 0x40, 0x03, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const SET_FRONT_PROCESS_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x03, 0x96, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xea, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const APPEARANCE_THEME: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x47, 0x43, 0x01, 0x00, 0x5b, 0x82,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x72, 0x00, 0x00,
        ];
        pub(super) const APPEARANCE_THEME_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x47, 0x43, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x24, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const RTL_DIRECTION: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xbb, 0x66, 0x01, 0x00, 0x33, 0x97,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc9, 0x73, 0x00, 0x00,
        ];
        pub(super) const RTL_DIRECTION_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xbb, 0x66, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2d, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
        ];
        pub(super) const ACCELERATION: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x53, 0xc4, 0x01, 0x00, 0x0b, 0x68,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x94, 0x73, 0x00, 0x00,
        ];
        pub(super) const ACCELERATION_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x53, 0xc4, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf8, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xaa, 0xaa, 0xaa,
        ];
        pub(super) const SPACE_MODE: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x7b, 0xc3, 0x01, 0x00, 0x5b, 0x82,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x73, 0x73, 0x00, 0x00,
        ];
        pub(super) const SPACE_MODE_REPLY: [u8; 44] = [
            0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x7b, 0xc3, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd7, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00,
        ];
        pub(super) const DOCK_RECT: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x5b, 0x82,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x07, 0x73, 0x00, 0x00,
        ];
        pub(super) const DOCK_RECT_REPLY: [u8; 60] = [
            0x12, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0x63, 0xc3, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x73, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2c, 0x42, 0x00, 0x80,
            0x36, 0x44, 0x00, 0x20, 0x95, 0x44, 0x00, 0x00, 0x8c, 0x42, 0x05, 0x00, 0x00, 0x00,
            0x02, 0x00, 0x00, 0x00,
        ];
        pub(super) const TIMEBASE: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x03, 0xc3, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa7, 0x74, 0x00, 0x00,
        ];
        pub(super) const TIMEBASE_REPLY: [u8; 44] = [
            0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0x03, 0xc3, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0b, 0x75, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x00, 0x00,
        ];
        pub(super) const DEBUG_OPTIONS: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xbf, 0x66, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x6b, 0x74, 0x00, 0x00,
        ];
        pub(super) const DEBUG_OPTIONS_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xbf, 0x66, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xcf, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const DEATH_WATCH: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0xaf, 0xc4, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x4c, 0x71, 0x00, 0x00,
        ];
        pub(super) const DEATH_WATCH_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0xaf, 0xc4, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb0, 0x71, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x03, 0x1a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00,
        ];
        pub(super) const DEVICES: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x9f, 0xc8, 0x01, 0x00, 0x0f, 0x8e,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd7, 0x73, 0x00, 0x00,
        ];
        pub(super) const DEVICES_REPLY: [u8; 56] = [
            0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x9f, 0xc8, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x3b, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0xd0, 0x93, 0x51, 0x29, 0xa0, 0x7f, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x3b, 0x03,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3b, 0x03, 0x00, 0x00,
        ];
        pub(super) const SPACES_REPLY: [u8; 56] = [
            0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x4f, 0x17, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0x73, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x4c, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x08, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const SPACES_FOR_WINDOWS_REPLY: [u8; 56] = [
            0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x37, 0x17, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb9, 0x73, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0xd0, 0x55, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x08, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const DISPLAY_SYSTEM_STATE: [u8; 40] = [
            0x12, 0x11, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x03, 0x43, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x7d, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const DISPLAY_SYSTEM_STATE_REPLY: [u8; 56] = [
            0x12, 0x00, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0x03, 0x43, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x67, 0x7d, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x60, 0x4b, 0x5c, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0xe6, 0x09,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xe6, 0x09, 0x00, 0x00,
        ];
    }

    /// The payload the relay forwards for a recorded request.
    fn forwarded(raw: &[u8]) -> Vec<u8> {
        encode_request::<()>(raw, |_, _, _| Ok(PortHandle(5)), |_, _, _| unreachable!()).unwrap()
    }

    fn call(port: PortKind, raw: &[u8]) -> Call {
        let payload = forwarded(raw);
        let id = Message::parse(&payload).unwrap().header.id;
        decode(port, id, &payload).unwrap()
    }

    /// A reply with the fields the relay owns (bits, reply port) set as in , and the bytes the stub left
    /// uninitialized (0xaa in the recording) taken from .
    fn same_as(ours: &[u8], recorded: &[u8], uninitialized: &[usize]) -> (Vec<u8>, Vec<u8>) {
        let mut ours = ours.to_vec();
        ours[..4].copy_from_slice(&recorded[..4]);
        ours[8..20].copy_from_slice(&recorded[8..20]);
        let mut recorded = recorded.to_vec();
        for &at in uninitialized {
            recorded[at] = ours[at];
        }
        (ours, recorded)
    }

    #[test]
    fn the_interest_lists_decode_from_the_recording() {
        let Call::SetConnectionNotifyInterests(list) =
            call(PortKind::Connection, &recorded::SET_CONNECTION_INTERESTS)
        else {
            panic!("wrong routine");
        };
        assert_eq!(list.kinds, [0x388, 0x38b, 0x38a].map(NotifyKind));
        let Call::SetProcessNotifyInterests(list) =
            call(PortKind::Connection, &recorded::SET_PROCESS_INTERESTS)
        else {
            panic!("wrong routine");
        };
        assert_eq!((list.option, list.kinds.len()), (Word(0), 18));
        assert_eq!(list.kinds[..3], [0xc8, 0x67, 0x66].map(NotifyKind));
        // The recorded reply of the connection list is a bare status.
        let reply = StatusReply::<SetConnectionNotifyInterests>::success();
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::SET_CONNECTION_INTERESTS_REPLY,
            &[],
        );
        assert_eq!(ours, recorded);
    }

    #[test]
    fn the_notification_word_follows_the_stubs_formula_on_a_recorded_connection() {
        let Call::SetNotifications(request) =
            call(PortKind::Connection, &recorded::SET_NOTIFICATIONS)
        else {
            panic!("wrong routine");
        };
        assert_eq!(
            request.psn,
            ProcessSerialNumber {
                high: 0,
                low: 0x34034
            }
        );
        assert_eq!((request.set, request.clear), (Word(0xd000), Word(0)));
        // The three calls Calculator made on its connection, in order, and what WindowServer answered.
        let mut word = SetNotifications::INITIAL;
        for (set, clear, answered) in [
            (0xd000, 0, 0xd010),
            (0x20d000, 0, 0x20d010),
            (0xc000, 0, 0x20d010),
        ] {
            let request = SetNotifications {
                psn: request.psn,
                set: Word(set),
                clear: Word(clear),
            };
            word = request.apply(word);
            assert_eq!(word, Word(answered));
        }
        // Clearing is the other half of the formula, checked against another recorded reply (set 0, clear 0xd000).
        let clearing = SetNotifications {
            psn: request.psn,
            set: Word(0),
            clear: Word(0xd000),
        };
        assert_eq!(clearing.apply(Word(0x20d010)), Word(0x200010));
        let reply = SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: Word(0xd010),
        };
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::SET_NOTIFICATIONS_REPLY,
            &[],
        );
        assert_eq!(ours, recorded);
    }

    #[test]
    fn the_status_only_replies_are_the_36_byte_status() {
        // The recorded gesture reply left its NDR record uninitialized (0xaa).
        let reply = StatusReply::<SetGestureEventSubmask>::success();
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::SET_GESTURE_SUBMASK_REPLY,
            &(24..32).collect::<Vec<_>>(),
        );
        assert_eq!(ours, recorded);
        let Call::SetGestureEventSubmask(request) =
            call(PortKind::Connection, &recorded::SET_GESTURE_SUBMASK)
        else {
            panic!("wrong routine");
        };
        assert_eq!(request.mask, GestureMask(0x2000_0000_0000_0000));
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&StatusReply::<CreateApplication>::success()),
            &recorded::CREATE_APPLICATION_REPLY,
            &[],
        );
        assert_eq!(ours, recorded);
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&StatusReply::<SetFrontProcess>::success()),
            &recorded::SET_FRONT_PROCESS_REPLY,
            &[],
        );
        assert_eq!(ours, recorded);
    }

    #[test]
    fn the_switches_answer_their_recorded_booleans() {
        let Call::EnableWindowModificationNotifications(request) =
            call(PortKind::Connection, &recorded::ENABLE_WINDOW_MODIFICATION)
        else {
            panic!("wrong routine");
        };
        assert_eq!(request.enable, Word(1));
        let pad = [37, 38, 39];
        let reply = PackagesEnableConnectionWindowModificationNotificationsReply { value: true };
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::ENABLE_WINDOW_MODIFICATION_REPLY,
            &pad,
        );
        assert_eq!(ours, recorded);
        let reply = PackagesEnableConnectionOcclusionNotificationsReply { value: false };
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::ENABLE_OCCLUSION_REPLY,
            &pad,
        );
        assert_eq!(ours, recorded);
    }

    #[test]
    fn create_application_and_set_front_process_decode_from_the_recording() {
        let Call::CreateApplication(app) =
            call(PortKind::Connection, &recorded::CREATE_APPLICATION)
        else {
            panic!("wrong routine");
        };
        assert_eq!(
            app.psn,
            ProcessSerialNumber {
                high: 0,
                low: 0x3_4034
            }
        );
        assert_eq!(app.pid, Pid(0x3ca));
        assert_eq!(app.name, "Calculator");
        assert_eq!(app.constants, [Word(0x186a6), Word(0x2030), Word(3)]);
        assert_eq!(app.trailer, [Word(0), Word(0), Word(0x10)]);
        // The typed request encodes to the recorded bytes, apart from the header bits that carry dispositions.
        let mut want = forwarded(&recorded::CREATE_APPLICATION);
        let ours = RequestMessage::encode(&app);
        want[..4].copy_from_slice(&ours[..4]);
        assert_eq!(ours, want);
        let Call::SetFrontProcess(front) = call(PortKind::Connection, &recorded::SET_FRONT_PROCESS)
        else {
            panic!("wrong routine");
        };
        assert_eq!(
            front.psn,
            ProcessSerialNumber {
                high: 0,
                low: 0x3_4034
            }
        );
        assert_eq!((front.options, front.window), (Word(0), Word(0)));
    }

    #[test]
    fn the_questions_answered_from_state_have_their_recorded_replies() {
        let pad = [37, 38, 39];
        for (reply, recorded, uninitialized) in [
            (
                ReplyMessage::encode(&GetAppearanceThemeReply { theme: Word(0) }),
                &recorded::APPEARANCE_THEME_REPLY[..],
                &[][..],
            ),
            (
                ReplyMessage::encode(&GetSystemUIHasRTLDirectionReply { rtl: false }),
                &recorded::RTL_DIRECTION_REPLY[..],
                &pad[..],
            ),
            (
                ReplyMessage::encode(&ServerMightHaveAccelerationReply { accelerated: false }),
                &recorded::ACCELERATION_REPLY[..],
                &pad[..],
            ),
            (
                ReplyMessage::encode(&GetSpaceManagementModeReply { mode: 1 }),
                &recorded::SPACE_MODE_REPLY[..],
                &[][..],
            ),
            (
                ReplyMessage::encode(&GetWindowServerTimebaseReply {
                    numerator: 1,
                    denominator: 1,
                }),
                &recorded::TIMEBASE_REPLY[..],
                &[][..],
            ),
            (
                ReplyMessage::encode(&GetDebugOptionsReply { options: Word(0) }),
                &recorded::DEBUG_OPTIONS_REPLY[..],
                &[][..],
            ),
        ] {
            let (ours, recorded) = same_as(&reply, recorded, uninitialized);
            assert_eq!(ours, recorded);
        }
        for raw in [
            &recorded::APPEARANCE_THEME[..],
            &recorded::RTL_DIRECTION[..],
            &recorded::ACCELERATION[..],
            &recorded::SPACE_MODE[..],
            &recorded::DOCK_RECT[..],
            &recorded::TIMEBASE[..],
            &recorded::DEBUG_OPTIONS[..],
            &recorded::DEVICES[..],
            &recorded::DEATH_WATCH[..],
        ] {
            let payload = forwarded(raw);
            let id = Message::parse(&payload).unwrap().header.id;
            let port = if id == SessionDeathWatchPort::ID
                || id == GetWindowServerTimebase::ID
                || id == GetDebugOptions::ID
            {
                PortKind::Session
            } else {
                PortKind::Connection
            };
            assert!(
                !matches!(decode(port, id, &payload), Ok(Call::Unhandled(_)) | Err(_)),
                "{id} did not decode"
            );
        }
    }

    #[test]
    fn the_dock_reply_is_four_floats_the_reason_and_the_orientation() {
        // Big Sur's Dock at the time: x 43, y 730, 1193 by 70 as floats, reason 5, orientation 2.
        let reply = GetDockRectWithReasonReply {
            rect: DesktopRect::new(43, 730, 1193, 70),
            reason: DockReason(5),
            orientation: DockOrientation::Bottom,
        };
        let (ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::DOCK_RECT_REPLY,
            &[],
        );
        assert_eq!(ours, recorded);
    }

    #[test]
    fn the_death_watch_and_array_replies_have_the_recorded_shape() {
        let reply = SessionDeathWatchPortReply {
            port: PortHandle::SESSION,
        };
        let (mut ours, recorded) = same_as(
            &ReplyMessage::encode(&reply),
            &recorded::DEATH_WATCH_REPLY,
            &[],
        );
        ours[28..32].copy_from_slice(&recorded[28..32]);
        assert_eq!(ours, recorded);
        // An array reply with no bytes: one out-of-line descriptor of size 0, the NDR record and a zero length.
        let reply = ArrayReply::<GetDevices>::new(Vec::new());
        let payload = ReplyMessage::encode(&reply);
        let message = Message::parse(&payload).unwrap();
        assert_eq!(message.descriptors.len(), 1);
        assert_eq!(message.header.size, 56);
        assert_eq!(message.header.id, MessageId(29755));
        assert_eq!(recorded::DEVICES_REPLY.len(), 56);
    }

    #[test]
    fn an_array_replys_count_is_in_the_unit_of_its_routine() {
        /// The reply with what depends on the sender's own memory and ports (the header's bits and reply port, the
        /// region's address and deallocate flag) as in `recorded`.
        fn ours<R: ArrayRoutine>(bytes: Vec<u8>, recorded: &[u8; 56]) -> Vec<u8> {
            let mut reply = ReplyMessage::encode(&ArrayReply::<R>::new(bytes));
            reply.truncate(recorded.len());
            for owned in [0..4, 8..20, 28..37] {
                reply[owned.clone()].copy_from_slice(&recorded[owned]);
            }
            reply
        }
        // One `u64` id: 8 bytes out of line and a count of 1.
        let one = 1u64.to_le_bytes().to_vec();
        assert_eq!(
            ours::<CopySpaces>(one.clone(), &recorded::SPACES_REPLY),
            recorded::SPACES_REPLY
        );
        assert_eq!(
            ours::<CopySpacesForWindows>(one, &recorded::SPACES_FOR_WINDOWS_REPLY),
            recorded::SPACES_FOR_WINDOWS_REPLY
        );
        // 827 bytes of property list and a count of 827.
        assert_eq!(
            ours::<GetDevices>(RECORDED_DEVICES.to_vec(), &recorded::DEVICES_REPLY),
            recorded::DEVICES_REPLY
        );
        // Two ids, which no recording has: 16 bytes and a count of 2.
        let two = ours::<CopySpaces>([1u64, 2].as_bytes().to_vec(), &recorded::SPACES_REPLY);
        assert_eq!((two[40], two[52]), (16, 2));
    }

    #[test]
    fn every_routine_is_in_the_table_under_its_name() {
        use crate::routine::Routine;
        let named: [(Option<&Routine>, &str); 19] = [
            (
                SetProcessNotifyInterests::routine(),
                "SetProcessNotifyInterests",
            ),
            (
                SetConnectionNotifyInterests::routine(),
                "SetConnectionNotifyInterests",
            ),
            (SetNotifications::routine(), "SetNotifications"),
            (SetGestureEventSubmask::routine(), "SetGestureEventSubmask"),
            (
                PackagesEnableConnectionWindowModificationNotifications::routine(),
                "PackagesEnableConnectionWindowModificationNotifications",
            ),
            (
                PackagesEnableConnectionOcclusionNotifications::routine(),
                "PackagesEnableConnectionOcclusionNotifications",
            ),
            (CreateApplication::routine(), "CreateApplication"),
            (SetFrontProcess::routine(), "SetFrontProcess"),
            (GetAppearanceTheme::routine(), "GetAppearanceTheme"),
            (
                GetSystemUIHasRTLDirection::routine(),
                "GetSystemUIHasRTLDirection",
            ),
            (
                ServerMightHaveAcceleration::routine(),
                "ServerMightHaveAcceleration",
            ),
            (GetSpaceManagementMode::routine(), "GetSpaceManagementMode"),
            (GetDockRectWithReason::routine(), "GetDockRectWithReason"),
            (
                GetWindowServerTimebase::routine(),
                "GetWindowServerTimebase",
            ),
            (GetDebugOptions::routine(), "GetDebugOptions"),
            (SessionDeathWatchPort::routine(), "SessionDeathWatchPort"),
            (GetDevices::routine(), "GetDevices"),
            (GetDisplaySystemState::routine(), "GetDisplaySystemState"),
            (crate::shmem::GetEventShmem::routine(), "GetEventShmem"),
        ];
        for (routine, name) in named {
            assert_eq!(routine.map(|routine| routine.name), Some(name));
        }
        assert_eq!(
            crate::shmem::GetDisplayShmem::routine().map(|r| r.name),
            Some("GetDisplayShmem")
        );
        assert_eq!(
            crate::shmem::GetRealtimeDisplayInfoShmem::routine().map(|r| r.name),
            Some("GetRealtimeDisplayInfoShmem")
        );
    }

    #[test]
    fn a_wrong_sized_list_is_refused() {
        let mut payload = forwarded(&recorded::SET_CONNECTION_INTERESTS);
        // The count says 2, the message holds 3 words.
        payload[32..36].copy_from_slice(&2u32.to_le_bytes());
        let message = Message::parse(&payload).unwrap();
        assert_eq!(
            SetConnectionNotifyInterests::decode(&message),
            Err(MigError::BadArguments)
        );
    }

    #[test]
    fn the_occlusion_switch_and_the_display_system_state_decode_from_the_recording() {
        let Call::EnableOcclusionNotifications(switch) =
            call(PortKind::Connection, &recorded::ENABLE_OCCLUSION)
        else {
            panic!("wrong routine");
        };
        assert_eq!(switch.enable, Word(1));
        let Call::GetDisplaySystemState(state) =
            call(PortKind::Session, &recorded::DISPLAY_SYSTEM_STATE)
        else {
            panic!("wrong routine");
        };
        assert_eq!((state.first, state.second), (Word(0), Word(0)));
        // The recorded reply is complex with one out-of-line descriptor, as ours is.
        let reply = ArrayReply::<GetDisplaySystemState>::new(Vec::new());
        let ours = ReplyMessage::encode(&reply);
        let ours = Message::parse(&ours).unwrap();
        let theirs = Message::parse(&recorded::DISPLAY_SYSTEM_STATE_REPLY).unwrap();
        assert_eq!(ours.descriptors.len(), theirs.descriptors.len());
        assert_eq!(ours.header.id, theirs.header.id);
        assert_eq!(ours.header.size, 56);
    }
}
