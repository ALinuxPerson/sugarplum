//! Validating a request the way the server's stubs do, and returning it typed.

use sugarplum_models::{MessageId, PortKind};
use sugarplum_skylight_protocol_base::calls;

use crate::backing::{BackingCall, BackingReply};
use crate::connection::{ConnectionCall, ConnectionReply};
use crate::displays::{DisplayCall, DisplayReply};
use crate::handshake::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, GetSessionPort, NewConnectionPort,
};
use crate::menu_bar::{MenuBarCall, MenuBarReply};
use crate::message::{Message, MessageError, MigError};
use crate::routine::{Routine, routine_by_id, served_on};
use crate::session::{
    CopySessionClientDictionary, CreateApplication, EventAppUnresponsiveStatus, GetAppearanceTheme,
    GetDebugOptions, GetDevices, GetDockRectWithReason, GetNextToFrontProcess,
    GetSystemUIHasRTLDirection, GetWindowServerTimebase, InitialEnableOfDisplayUpdates,
    PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, PostBroadcastNotification,
    ServerMightHaveAcceleration, SessionDeathWatchPort, SetConnectionNotifyInterests,
    SetDockRectWithReason, SetFrontProcess, SetGestureEventSubmask, SetNotifications,
    SetProcessNotifyInterests, SetUniversalOwner,
};
use crate::shmem::{
    GetDisplayShmem, GetEventShmem, GetRealtimeDisplayDataShmemPort, GetRealtimeDisplayInfoShmem,
};
use crate::spaces::{SpaceCall, SpaceReply};
use crate::status_bar::{StatusBarCall, StatusBarReply};
use crate::surface::{SurfaceCall, SurfaceReply};
use crate::window::{WindowCall, WindowReply};

calls! {
    /// A request that passed the generic checks.
    Call -> CallReply {
        GetSessionPort(GetSessionPort),
        GetCoreGraphicsServerVersion(GetCoreGraphicsServerVersion),
        NewConnectionPort(NewConnectionPort),
        ConnectionGetPidAndVersion(ConnectionGetPidAndVersion),
        GetEventShmem(GetEventShmem),
        GetDisplayShmem(GetDisplayShmem),
        GetRealtimeDisplayInfoShmem(GetRealtimeDisplayInfoShmem),
        GetRealtimeDisplayDataShmemPort(GetRealtimeDisplayDataShmemPort),
        SetProcessNotifyInterests(SetProcessNotifyInterests),
        SetConnectionNotifyInterests(SetConnectionNotifyInterests),
        SetNotifications(SetNotifications),
        SetGestureEventSubmask(SetGestureEventSubmask),
        EnableWindowModificationNotifications(PackagesEnableConnectionWindowModificationNotifications),
        EnableOcclusionNotifications(PackagesEnableConnectionOcclusionNotifications),
        CreateApplication(CreateApplication),
        SetFrontProcess(SetFrontProcess),
        GetNextToFrontProcess(GetNextToFrontProcess),
        GetAppearanceTheme(GetAppearanceTheme),
        GetSystemUIHasRTLDirection(GetSystemUIHasRTLDirection),
        ServerMightHaveAcceleration(ServerMightHaveAcceleration),
        GetDockRectWithReason(GetDockRectWithReason),
        GetWindowServerTimebase(GetWindowServerTimebase),
        GetDebugOptions(GetDebugOptions),
        SessionDeathWatchPort(SessionDeathWatchPort),
        GetDevices(GetDevices),
        SetUniversalOwner(SetUniversalOwner),
        SetDockRectWithReason(SetDockRectWithReason),
        PostBroadcastNotification(PostBroadcastNotification),
        EventAppUnresponsiveStatus(EventAppUnresponsiveStatus),
        InitialEnableOfDisplayUpdates(InitialEnableOfDisplayUpdates),
        CopySessionClientDictionary(CopySessionClientDictionary),
    }
    groups {
        /// A window routine, see [`window`](crate::window).
        Window(WindowCall -> WindowReply),
        /// A connection-level routine, see [`connection`](crate::connection).
        Connection(ConnectionCall -> ConnectionReply),
        /// A routine about the displays, see [`displays`](crate::displays).
        Displays(DisplayCall -> DisplayReply),
        /// A routine about Spaces, see [`spaces`](crate::spaces).
        Spaces(SpaceCall -> SpaceReply),
        /// A routine of a window's backing, see [`backing`](crate::backing).
        Backing(BackingCall -> BackingReply),
        /// A routine of a window's surfaces, see [`surface`](crate::surface).
        Surface(SurfaceCall -> SurfaceReply),
        /// A routine about the menu bar, see [`menu_bar`](crate::menu_bar).
        MenuBar(MenuBarCall -> MenuBarReply),
        /// A routine about the menu bar's status items, see [`status_bar`](crate::status_bar).
        StatusBar(StatusBarCall -> StatusBarReply),
    }
    otherwise {
        /// A routine the server has, valid in size and shape, that is not decoded yet.
        Unhandled(&'static Routine),
    }
}

/// Why a request is refused, and with which error reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The payload is not a whole message.
    #[error("malformed message: {0}")]
    Malformed(#[source] MessageError),
    /// The frame and the message disagree about the id.
    #[error("the frame says id {frame} and the message says {message}")]
    IdMismatch {
        /// The id in the frame.
        frame: MessageId,
        /// The id in the message header.
        message: MessageId,
    },
    /// No routine has this id on this port.
    #[error("no routine with id {0} on this port")]
    UnknownId(MessageId),
    /// The size or complexity does not fit the routine.
    #[error("request does not fit {routine}")]
    Shape {
        /// The routine's name.
        routine: &'static str,
    },
    /// The routine's own arguments are wrong.
    #[error("{error} in {routine}")]
    Arguments {
        /// The routine's name.
        routine: &'static str,
        /// The error the stub replies.
        error: MigError,
    },
}

impl Rejection {
    /// The error the reply carries.
    #[must_use]
    pub const fn error(&self) -> MigError {
        match *self {
            Self::UnknownId(_) => MigError::BadId,
            Self::Arguments { error, .. } => error,
            Self::Malformed(_) | Self::IdMismatch { .. } | Self::Shape { .. } => {
                MigError::BadArguments
            }
        }
    }
}

/// Decode a request that arrived on a port of kind `port`. `frame_id` is the id the envelope announced.
///
/// # Errors
///
/// Returns the [`Rejection`] whose [`error`](Rejection::error) the error reply carries.
pub fn decode(port: PortKind, frame_id: MessageId, payload: &[u8]) -> Result<Call, Rejection> {
    let message = Message::parse(payload).map_err(Rejection::Malformed)?;
    if message.header.id != frame_id {
        return Err(Rejection::IdMismatch {
            frame: frame_id,
            message: message.header.id,
        });
    }
    let routine = routine_by_id(frame_id)
        .filter(|routine| served_on(port, routine.subsystem))
        .ok_or(Rejection::UnknownId(frame_id))?;
    routine
        .check(message.header.size, message.header.complex())
        .map_err(|_| Rejection::Shape {
            routine: routine.name,
        })?;
    Call::decode(frame_id, &message).map_or(Ok(Call::Unhandled(routine)), |call| {
        call.map_err(|error| Rejection::Arguments {
            routine: routine.name,
            error,
        })
    })
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{
        ColorSpaceId, ConnectionId, EventFlags, Pid, PortHandle, ProcessSerialNumber, Stride,
        SymbolicHotKey, VirtualKeycode, WindowId, WindowTags,
    };

    use super::*;
    use crate::backing::{
        FlushRegion, GetWindowBackingInfo, GetWindowBackingInfoReply, GetWindowBackingPort,
        GetWindowBackingPortReply, SynchronizeWindowBackingStore,
    };
    use crate::connection::{
        GetSymbolicHotKeyRepresentation, GetSymbolicHotKeyRepresentationReply,
        HotKeyRepresentation, HotKeyTrigger, IsSymbolicHotKeyEnabled, KeyEquivalent,
        RegisterColorSpace, RegisterColorSpaceReply, SetSymbolicHotKeyEnabled,
        recorded_color_space,
    };
    use crate::handshake::{
        ClientFlags, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
        GetSessionPortReply, NewConnectionPortReply, UnknownWord,
    };
    use crate::message::{Disposition, MessageBuilder, encode_request};
    use crate::replies::WordsReply;
    use crate::routine::{Reply, ReplyMessage, RequestMessage};
    use crate::window::{
        DoDeferredOrdering, GetOnScreenWindowCount, GetWindowListWithTags,
        GetWindowListWithTagsReply,
    };

    /// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of each
    /// kernel-delivered message), and the replies it built.
    mod recorded {
        pub(super) const ON_SCREEN_COUNT: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x3b, 0xa4, 0x01, 0x00, 0x0b, 0x68,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x54, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x0b, 0x68, 0x01, 0x00,
        ];
        pub(super) const ON_SCREEN_COUNT_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0x3b, 0xa4, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
        ];
        pub(super) const HOT_KEY_ENABLED: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xb3, 0x34, 0x00, 0x00, 0x03, 0x1c,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x75, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0xa4, 0x00, 0x00, 0x00,
        ];
        pub(super) const HOT_KEY_ENABLED_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xb3, 0x34, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xd9, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        // From `goal27-mig-paired-3`: two windows, a child in front of its parent.
        pub(super) const WINDOW_LIST: [u8; 60] = [
            0x12, 0x11, 0x00, 0x00, 0x3c, 0x00, 0x00, 0x00, 0xfb, 0x19, 0x02, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x52, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x93, 0x37, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const WINDOW_LIST_REPLY: [u8; 52] = [
            0x12, 0x00, 0x00, 0x00, 0x34, 0x00, 0x00, 0x00, 0xfb, 0x19, 0x02, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb6, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x49, 0x00,
            0x00, 0x00, 0x3f, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
        ];
        // From `goal27-mig-paired-3`.
        pub(super) const HOT_KEY_REPRESENTATION: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xbb, 0x34, 0x00, 0x00, 0x03, 0x1c,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x7e, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0xa4, 0x00, 0x00, 0x00,
        ];
        pub(super) const HOT_KEY_REPRESENTATION_REPLY: [u8; 88] = [
            0x12, 0x00, 0x00, 0x00, 0x58, 0x00, 0x00, 0x00, 0xbb, 0x34, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe2, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xa4, 0x00, 0x00, 0x00, 0xff, 0xff,
            0xfb, 0xff, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x08, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const REGISTER_COLOR_SPACE: [u8; 56] = [
            0x12, 0x11, 0x00, 0x80, 0x38, 0x00, 0x00, 0x00, 0xe3, 0x82, 0x01, 0x00, 0x03, 0x1c,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x9d, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x50, 0xff, 0x0a, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0xfa, 0x0e,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xfa, 0x0e, 0x00, 0x00,
        ];
        pub(super) const REGISTER_COLOR_SPACE_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x00, 0x28, 0x00, 0x00, 0x00, 0xe3, 0x82, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x75, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xe3, 0x6e, 0xa0, 0x7b,
        ];
        pub(super) const DEFERRED_ORDERING: [u8; 68] = [
            0x00, 0x11, 0x00, 0x00, 0x44, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb8, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x2f, 0xf0, 0x02, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3f, 0x00, 0x00, 0x00, 0xcb, 0xc8, 0xaa, 0x91,
            0x0f, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0a, 0x00, 0x00, 0x00,
        ];
        pub(super) const SYNCHRONIZE_BACKING: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xab, 0x82, 0x01, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x66, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x39, 0x00, 0x00, 0x00,
        ];
        pub(super) const SYNCHRONIZE_BACKING_REPLY: [u8; 36] = [
            0x12, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xab, 0x82, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xca, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        pub(super) const BACKING_INFO: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x1f, 0xba, 0x01, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x63, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x3a, 0x00, 0x00, 0x00,
        ];
        pub(super) const BACKING_INFO_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0x1f, 0xba, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc7, 0x72, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x13, 0x82, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00,
        ];
        pub(super) const BACKING_PORT: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x17, 0x82, 0x01, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x64, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x3a, 0x00, 0x00, 0x00,
        ];
        pub(super) const BACKING_PORT_REPLY: [u8; 64] = [
            0x12, 0x00, 0x00, 0x80, 0x40, 0x00, 0x00, 0x00, 0x17, 0x82, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc8, 0x72, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x23, 0xba, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0xe0, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x14, 0x00, 0x00, 0x01, 0xaa, 0xaa, 0xaa,
        ];
        pub(super) const FLUSH_REGION: [u8; 60] = [
            0x00, 0x11, 0x00, 0x80, 0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x93, 0x37,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x61, 0x72, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x50, 0xff, 0x0a, 0x01, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x01, 0x24, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3a, 0x00, 0x00, 0x00,
            0x24, 0x00, 0x00, 0x00,
        ];
        pub(super) const FLUSH_REGION_BYTES: [u8; 36] = [
            0x00, 0x00, 0x00, 0x80, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x04, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00,
            0x02, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0x7f,
        ];
        pub(super) const GET_SESSION_PORT: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x87, 0x6c, 0x01, 0x00, 0x03, 0xbb,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x52, 0x71, 0x00, 0x00,
        ];
        pub(super) const GET_SESSION_PORT_REPLY: [u8; 40] = [
            0x12, 0x00, 0x00, 0x80, 0x28, 0x00, 0x00, 0x00, 0x87, 0x6c, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xb6, 0x71, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x03, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00,
        ];
        pub(super) const GET_CG_VERSION: [u8; 24] = [
            0x12, 0x11, 0x00, 0x00, 0x18, 0x00, 0x00, 0x00, 0x8b, 0x6c, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x48, 0x71, 0x00, 0x00,
        ];
        pub(super) const GET_CG_VERSION_REPLY: [u8; 60] = [
            0x12, 0x00, 0x00, 0x80, 0x3c, 0x00, 0x00, 0x00, 0x8b, 0x6c, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xac, 0x71, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x03, 0x21, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x58, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0xaa, 0xaa, 0xaa,
        ];
        /// Calculator's `NewConnectionPort` and its reply, with connection id 0x1660f.
        pub(super) const NEW_CONNECTION_PORT: [u8; 0x5c] = [
            0x12, 0x11, 0x00, 0x80, 0x5c, 0x00, 0x00, 0x00, 0x87, 0x96, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x68, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x57, 0x43, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x15, 0x00, 0x00, 0x00,
            0x63, 0x6f, 0x6d, 0x2e, 0x61, 0x70, 0x70, 0x6c, 0x65, 0x2e, 0x63, 0x61, 0x6c, 0x63,
            0x75, 0x6c, 0x61, 0x74, 0x6f, 0x72, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
        ];
        pub(super) const NEW_CONNECTION_PORT_REPLY: [u8; 52] = [
            0x12, 0x00, 0x00, 0x80, 0x34, 0x00, 0x00, 0x00, 0x87, 0x96, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xcc, 0x74, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00,
            0x0f, 0x66, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x14, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x0f, 0x66, 0x01, 0x00,
        ];
        pub(super) const CONNECTION_GET_PID: [u8; 36] = [
            0x12, 0x11, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0xcb, 0xc7, 0x01, 0x00, 0x03, 0x21,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x69, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x0f, 0xce, 0x01, 0x00,
        ];
        pub(super) const CONNECTION_GET_PID_REPLY: [u8; 44] = [
            0x12, 0x00, 0x00, 0x00, 0x2c, 0x00, 0x00, 0x00, 0xcb, 0xc7, 0x01, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xcd, 0x74, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x9c, 0x03, 0x00, 0x00, 0x66, 0x08,
            0x00, 0x00,
        ];
    }

    /// The payload the relay forwards for a recorded request: ports and handles in place of names.
    fn forwarded(raw: &[u8], handle: u32) -> Vec<u8> {
        encode_request::<()>(
            raw,
            |_, _, _| Ok(PortHandle(handle)),
            |_, _, _| unreachable!(),
        )
        .unwrap()
    }

    /// A reply with the fields the relay owns (bits, reply port) set as in `recorded`.
    fn as_recorded(reply: &[u8], recorded: &[u8]) -> Vec<u8> {
        let mut message = reply.to_vec();
        message[..4].copy_from_slice(&recorded[..4]);
        message[8..20].copy_from_slice(&recorded[8..20]);
        message
    }

    /// The payload the relay forwards for a recorded request with out-of-line bytes.
    fn forwarded_with(raw: &[u8], bytes: &[u8]) -> Vec<u8> {
        encode_request::<()>(raw, |_, _, _| unreachable!(), |_, _, _| Ok(bytes.to_vec())).unwrap()
    }

    /// A recorded request's payload encodes back to the same bytes from what was decoded (the header's disposition bits,
    /// which the encoders leave out, aside).
    fn assert_round_trip(port: PortKind, id: i32, payload: &[u8]) -> Call {
        let call = decode(port, MessageId(id), payload).unwrap();
        let encoded = call.encode().unwrap();
        let mut want = payload.to_vec();
        want[..4].copy_from_slice(&encoded[..4]);
        assert_eq!(encoded, want, "{id}");
        call
    }

    #[test]
    fn the_recorded_on_screen_count_hot_key_and_color_space_requests_and_replies() {
        let call = assert_round_trip(
            PortKind::Connection,
            29268,
            &forwarded(&recorded::ON_SCREEN_COUNT, 0),
        );
        assert_eq!(
            call,
            Call::Window(WindowCall::OnScreenCount(GetOnScreenWindowCount {
                cid: ConnectionId(0x1680b)
            }))
        );
        assert_eq!(
            as_recorded(
                &ReplyMessage::encode(&WordsReply::<GetOnScreenWindowCount, 1>::new([3])),
                &recorded::ON_SCREEN_COUNT_REPLY
            ),
            recorded::ON_SCREEN_COUNT_REPLY
        );
        let call = assert_round_trip(
            PortKind::Session,
            29813,
            &forwarded(&recorded::HOT_KEY_ENABLED, 0),
        );
        assert_eq!(
            call,
            Call::Connection(ConnectionCall::HotKeyEnabled(IsSymbolicHotKeyEnabled {
                hot_key: SymbolicHotKey(0xa4)
            }))
        );
        assert_eq!(
            as_recorded(
                &ReplyMessage::encode(&WordsReply::<IsSymbolicHotKeyEnabled, 1>::new([1])),
                &recorded::HOT_KEY_ENABLED_REPLY
            ),
            recorded::HOT_KEY_ENABLED_REPLY
        );
        // `goal27-mig-paired-3`, the whole request: hot key 0x9c off.
        let request = SetSymbolicHotKeyEnabled {
            hot_key: SymbolicHotKey(0x9c),
            enabled: false,
        };
        let mut payload = MessageBuilder::request(MessageId(29814)).ndr().build();
        payload.extend([0x9c, 0, 0, 0, 0, 0, 0, 0]);
        payload[4] = 40;
        let call = assert_round_trip(PortKind::Session, 29814, &payload);
        assert_eq!(
            call,
            Call::Connection(ConnectionCall::SetHotKeyEnabled(request))
        );
        let color_space = recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).unwrap();
        let payload = forwarded_with(&recorded::REGISTER_COLOR_SPACE, color_space.as_ref());
        let call = assert_round_trip(PortKind::Session, 29853, &payload);
        assert_eq!(
            call,
            Call::Connection(ConnectionCall::RegisterColorSpace(RegisterColorSpace {
                color_space
            }))
        );
        assert_eq!(
            as_recorded(
                &ReplyMessage::encode(&RegisterColorSpaceReply {
                    id: ColorSpaceId(0x7ba0_6ee3)
                }),
                &recorded::REGISTER_COLOR_SPACE_REPLY
            ),
            recorded::REGISTER_COLOR_SPACE_REPLY
        );
    }

    #[test]
    fn the_recorded_window_list_request_and_reply() {
        let call = assert_round_trip(
            PortKind::Connection,
            29266,
            &forwarded(&recorded::WINDOW_LIST, 0),
        );
        assert_eq!(
            call,
            Call::Window(WindowCall::WindowList(GetWindowListWithTags {
                cid: ConnectionId(0x3793),
                max: 2,
                on_screen: true,
                any_set: WindowTags::default(),
                any_clear: WindowTags::default(),
            }))
        );
        let reply = GetWindowListWithTagsReply {
            windows: vec![WindowId(0x49), WindowId(0x3f)],
        };
        assert_eq!(
            as_recorded(&ReplyMessage::encode(&reply), &recorded::WINDOW_LIST_REPLY),
            recorded::WINDOW_LIST_REPLY
        );
        // No windows: 44 bytes, both counts 0.
        let none = ReplyMessage::encode(&GetWindowListWithTagsReply { windows: vec![] });
        assert_eq!((none.len(), &none[32..]), (44, &[0; 12][..]));
        // The masks are 64-bit values that are not aligned: A at 44, B at 52; and only a flag's first byte counts.
        let mut masked = forwarded(&recorded::WINDOW_LIST, 0);
        masked[40..44].copy_from_slice(&[0, 0xaa, 0xaa, 0xaa]);
        for (value, byte) in (1..).zip(&mut masked[44..60]) {
            *byte = value;
        }
        assert_eq!(
            decode(PortKind::Connection, MessageId(29266), &masked).unwrap(),
            Call::Window(WindowCall::WindowList(GetWindowListWithTags {
                cid: ConnectionId(0x3793),
                max: 2,
                on_screen: false,
                any_set: WindowTags::from_low_u64(0x0807_0605_0403_0201),
                any_clear: WindowTags::from_low_u64(0x100f_0e0d_0c0b_0a09),
            }))
        );
    }

    #[test]
    fn the_recorded_hot_key_representation_request_and_reply() {
        let call = assert_round_trip(
            PortKind::Session,
            29822,
            &forwarded(&recorded::HOT_KEY_REPRESENTATION, 0),
        );
        assert_eq!(
            call,
            Call::Connection(ConnectionCall::HotKeyRepresentation(
                GetSymbolicHotKeyRepresentation {
                    hot_key: SymbolicHotKey(0xa4)
                }
            ))
        );
        let encoded = |trigger, flags| {
            ReplyMessage::encode(&GetSymbolicHotKeyRepresentationReply {
                hot_key: SymbolicHotKey(0xa4),
                representation: HotKeyRepresentation { trigger, flags },
            })
        };
        // The recorded machine's user settings had changed the default.
        let modifiers = HotKeyTrigger::Modifiers {
            up: EventFlags::from_bits_retain(0xfffb_ffff),
            down: EventFlags::CONTROL,
        };
        let reply = encoded(modifiers, 8);
        assert_eq!(
            as_recorded(&reply, &recorded::HOT_KEY_REPRESENTATION_REPLY),
            recorded::HOT_KEY_REPRESENTATION_REPLY
        );
        // The kind and the word after it, which is 1 for a mouse button only.
        let tail = |trigger| encoded(trigger, 0)[80..].to_vec();
        let key = HotKeyTrigger::Key(KeyEquivalent {
            character: 0,
            key_code: VirtualKeycode(0),
            modifiers: EventFlags::empty(),
        });
        assert_eq!(tail(key), [1, 0, 0, 0, 0, 0, 0, 0]);
        let button = HotKeyTrigger::MouseButton([0; 3]);
        assert_eq!(tail(button), [2, 0, 0, 0, 1, 0, 0, 0]);
    }

    #[test]
    fn the_recorded_deferred_ordering_decodes_every_field() {
        let call = assert_round_trip(
            PortKind::Connection,
            29368,
            &forwarded(&recorded::DEFERRED_ORDERING, 0),
        );
        assert_eq!(
            call,
            Call::Window(WindowCall::DeferredOrdering(DoDeferredOrdering {
                psn: ProcessSerialNumber {
                    high: 0,
                    low: 0x2_f02f
                },
                force: 0,
                activate: 1,
                wid: WindowId(0x3f),
                event_time: sugarplum_models::HostTime::from_nanos(0x0f_91aa_c8cb),
                event_number: 0,
                activation_number: 10,
            }))
        );
    }

    #[test]
    fn the_recorded_backing_requests_and_replies() {
        let port = PortKind::Connection;
        let wid = WindowId(0x39);
        let call = assert_round_trip(port, 29286, &forwarded(&recorded::SYNCHRONIZE_BACKING, 0));
        assert_eq!(
            call,
            Call::Backing(BackingCall::Synchronize(SynchronizeWindowBackingStore {
                wid
            }))
        );
        let status = Reply::<SynchronizeWindowBackingStore>::payload(&()).unwrap();
        assert_eq!(
            as_recorded(&status, &recorded::SYNCHRONIZE_BACKING_REPLY),
            recorded::SYNCHRONIZE_BACKING_REPLY
        );

        let wid = WindowId(0x3a);
        let call = assert_round_trip(port, 29283, &forwarded(&recorded::BACKING_INFO, 0));
        assert_eq!(
            call,
            Call::Backing(BackingCall::Info(GetWindowBackingInfo { wid }))
        );
        let info = ReplyMessage::encode(&GetWindowBackingInfoReply {
            info: PortHandle(0x1_8213),
        });
        assert_eq!(
            as_recorded(&info, &recorded::BACKING_INFO_REPLY),
            recorded::BACKING_INFO_REPLY
        );

        let call = assert_round_trip(port, 29284, &forwarded(&recorded::BACKING_PORT, 0));
        assert_eq!(
            call,
            Call::Backing(BackingCall::Port(GetWindowBackingPort { wid }))
        );
        let pixels = ReplyMessage::encode(&GetWindowBackingPortReply {
            pixels: PortHandle(0x1_ba23),
            size: 0x1_e000,
            row_bytes: Stride(0x1400),
            has_alpha: true,
        });
        // The recording's three bytes after the last one are stack garbage; ours are zero.
        let mut want = recorded::BACKING_PORT_REPLY;
        want[61..].fill(0);
        assert_eq!(as_recorded(&pixels, &want), want);

        let payload = forwarded_with(&recorded::FLUSH_REGION, &recorded::FLUSH_REGION_BYTES);
        let Call::Backing(BackingCall::Flush(flush)) = assert_round_trip(port, 29281, &payload)
        else {
            panic!("not a flush");
        };
        assert_eq!(flush.wid, wid);
        let bounds = flush.shape.unwrap().bounds().unwrap();
        assert_eq!(
            (bounds.min.x, bounds.min.y, bounds.max.x, bounds.max.y),
            (0, 0, 1280, 24)
        );
    }

    #[test]
    fn a_flush_of_no_bytes_is_the_whole_window() {
        let all = FlushRegion {
            wid: WindowId(7),
            shape: None,
        };
        let payload = all.encode();
        assert_eq!(payload.len(), 60);
        assert_eq!(
            decode(PortKind::Connection, FlushRegion::ID, &payload),
            Ok(Call::Backing(BackingCall::Flush(all)))
        );
    }

    #[test]
    fn the_new_routines_refuse_wrong_sizes_complex_flags_and_counts_with_the_stubs_errors() {
        /// The error a request the stub refuses is answered with.
        fn refusal(port: PortKind, payload: &[u8]) -> MigError {
            let id = Message::parse(payload).unwrap().header.id;
            decode(port, id, payload).unwrap_err().error()
        }

        // A word too many, on every plain request: the stub's size check.
        for (port, raw) in [
            (PortKind::Connection, &recorded::ON_SCREEN_COUNT[..]),
            (PortKind::Session, &recorded::HOT_KEY_ENABLED),
            (PortKind::Connection, &recorded::DEFERRED_ORDERING),
            (PortKind::Connection, &recorded::SYNCHRONIZE_BACKING),
            (PortKind::Connection, &recorded::BACKING_INFO),
            (PortKind::Connection, &recorded::BACKING_PORT),
        ] {
            let mut long = forwarded(raw, 0);
            long.extend([0; 4]);
            long[4..8].copy_from_slice(&(raw.len() as u32 + 4).to_le_bytes());
            assert_eq!(refusal(port, &long), MigError::BadArguments);
            // Marked complex: the stub refuses that too.
            let mut complex = forwarded(raw, 0);
            complex[3] |= 0x80;
            assert_eq!(refusal(port, &complex), MigError::BadArguments);
        }
        let color_space = recorded_color_space(ColorSpaceId(0x7ba0_6ee3)).unwrap();
        for (port, payload) in [
            (
                PortKind::Session,
                forwarded_with(&recorded::REGISTER_COLOR_SPACE, color_space.as_ref()),
            ),
            (
                PortKind::Connection,
                forwarded_with(&recorded::FLUSH_REGION, &recorded::FLUSH_REGION_BYTES),
            ),
        ] {
            // The byte count is the last word of the message; the blob follows it.
            let size = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
            let mut miscounted = payload.clone();
            miscounted[size - 4] ^= 4;
            assert_eq!(refusal(port, &miscounted), MigError::TypeError);
            // Not marked complex.
            let mut plain = payload.clone();
            plain[3] &= 0x7f;
            assert!(matches!(
                decode(port, Message::parse(&payload).unwrap().header.id, &plain),
                Err(Rejection::Shape { .. } | Rejection::Malformed(_))
            ));
        }
        // A port where the out-of-line region belongs.
        for (id, size) in [(RegisterColorSpace::ID, 12), (FlushRegion::ID, 16)] {
            let port = if id == FlushRegion::ID {
                PortKind::Connection
            } else {
                PortKind::Session
            };
            let payload = MessageBuilder::request(id)
                .port(PortHandle(3), Disposition::CopySend)
                .body(&vec![0; size + 4])
                .build();
            assert!(matches!(
                decode(port, id, &payload),
                Err(Rejection::Arguments {
                    error: MigError::TypeError,
                    ..
                })
            ));
        }
        // Bytes that are not a region flush nothing.
        let mut garbage = forwarded_with(&recorded::FLUSH_REGION, &recorded::FLUSH_REGION_BYTES);
        let blob = garbage.len() - recorded::FLUSH_REGION_BYTES.len();
        garbage[blob..blob + 4].copy_from_slice(&1u32.to_le_bytes());
        assert_eq!(refusal(PortKind::Connection, &garbage), MigError::CgFailure);
    }

    #[test]
    fn recorded_requests_decode_to_typed_requests() {
        let get = |raw: &[u8], port, id| decode(port, MessageId(id), &forwarded(raw, 0));
        assert_eq!(
            get(&recorded::GET_SESSION_PORT, PortKind::Service, 29010),
            Ok(Call::GetSessionPort(GetSessionPort))
        );
        assert_eq!(
            get(&recorded::GET_CG_VERSION, PortKind::Session, 29000),
            Ok(Call::GetCoreGraphicsServerVersion(
                GetCoreGraphicsServerVersion
            ))
        );
        assert_eq!(
            get(&recorded::CONNECTION_GET_PID, PortKind::Session, 29801),
            Ok(Call::ConnectionGetPidAndVersion(
                ConnectionGetPidAndVersion {
                    cid: ConnectionId(0x1ce0f)
                }
            ))
        );
        let new = decode(
            PortKind::Session,
            MessageId(29800),
            &forwarded(&recorded::NEW_CONNECTION_PORT, 0x14357),
        );
        assert_eq!(
            new,
            Ok(Call::NewConnectionPort(NewConnectionPort {
                event_port: PortHandle(0x14357),
                bundle: "com.apple.calculator".into(),
                flags: ClientFlags([0, 0, 1]),
            }))
        );
    }

    #[test]
    fn typed_requests_encode_to_the_recorded_bytes() {
        let Ok(Call::NewConnectionPort(new)) = decode(
            PortKind::Session,
            MessageId(29800),
            &forwarded(&recorded::NEW_CONNECTION_PORT, 5),
        ) else {
            panic!("recorded request does not decode");
        };
        // The recorded header bits carry the port dispositions, which the encoders leave out.
        let same = |encoded: Vec<u8>, raw: &[u8], handle| {
            let mut want = forwarded(raw, handle);
            want[..4].copy_from_slice(&encoded[..4]);
            assert_eq!(encoded, want);
        };
        same(
            RequestMessage::encode(&new),
            &recorded::NEW_CONNECTION_PORT,
            5,
        );
        same(
            RequestMessage::encode(&GetSessionPort),
            &recorded::GET_SESSION_PORT,
            0,
        );
        same(
            RequestMessage::encode(&GetCoreGraphicsServerVersion),
            &recorded::GET_CG_VERSION,
            0,
        );
        same(
            RequestMessage::encode(&ConnectionGetPidAndVersion {
                cid: ConnectionId(0x1ce0f),
            }),
            &recorded::CONNECTION_GET_PID,
            0,
        );
    }

    #[test]
    fn typed_replies_are_the_recorded_bytes_apart_from_what_the_relay_owns() {
        // The port names become the relay's reserved handles, and the cid is the server's choice.
        let mut expected = recorded::GET_SESSION_PORT_REPLY;
        expected[28..32].copy_from_slice(&PortHandle::SESSION.0.to_le_bytes());
        assert_eq!(
            as_recorded(&ReplyMessage::encode(&GetSessionPortReply), &expected),
            expected
        );

        let mut expected = recorded::GET_CG_VERSION_REPLY;
        expected[28..32].copy_from_slice(&PortHandle::SESSION.0.to_le_bytes());
        expected[57..60].fill(0); // the recorded bytes after the flag were uninitialized
        let reply = ReplyMessage::encode(&GetCoreGraphicsServerVersionReply::default());
        assert_eq!(as_recorded(&reply, &expected), expected);

        let mut expected = recorded::NEW_CONNECTION_PORT_REPLY;
        expected[28..32].copy_from_slice(&PortHandle::CONNECTION.0.to_le_bytes());
        let reply = ReplyMessage::encode(&NewConnectionPortReply {
            cid: ConnectionId(0x1660f),
        });
        assert_eq!(as_recorded(&reply, &expected), expected);

        let mut expected = recorded::CONNECTION_GET_PID_REPLY;
        expected[40..44].fill(0); // the second word is not understood and is sent as zero
        let reply = ConnectionGetPidAndVersionReply {
            pid: Pid(0x39c),
            version: UnknownWord(0),
        }
        .encode();
        assert_eq!(as_recorded(&reply, &expected), expected);
    }

    #[test]
    fn requests_that_do_not_fit_get_the_stubs_codes() {
        let id = |payload: &[u8]| Message::parse(payload).unwrap().header.id;
        // An id nobody serves, and a routine on the wrong port.
        let mut unknown = MessageBuilder::request(MessageId(40000)).build();
        assert_eq!(
            decode(PortKind::Session, MessageId(40000), &unknown),
            Err(Rejection::UnknownId(MessageId(40000)))
        );
        assert_eq!(Rejection::UnknownId(MessageId(1)).error(), MigError::BadId);
        assert_eq!(
            decode(
                PortKind::Connection,
                MessageId(29010),
                &forwarded(&recorded::GET_SESSION_PORT, 0)
            ),
            Err(Rejection::UnknownId(MessageId(29010)))
        );
        // A frame that announces another id than the message has.
        assert!(matches!(
            decode(
                PortKind::Service,
                MessageId(29000),
                &forwarded(&recorded::GET_SESSION_PORT, 0)
            ),
            Err(Rejection::IdMismatch {
                frame: MessageId(29000),
                message: MessageId(29010)
            })
        ));
        // A fixed-size request of the wrong size, and a simple message where a complex one is required.
        let mut long = forwarded(&recorded::GET_SESSION_PORT, 0);
        long.extend_from_slice(&[0; 4]);
        long[4..8].copy_from_slice(&28u32.to_le_bytes());
        let rejection = decode(PortKind::Service, MessageId(29010), &long).unwrap_err();
        assert_eq!(
            rejection,
            Rejection::Shape {
                routine: "GetSessionPort"
            }
        );
        assert_eq!(rejection.error(), MigError::BadArguments);
        let mut simple = forwarded(&recorded::NEW_CONNECTION_PORT, 7);
        simple[..4].copy_from_slice(&0x1112u32.to_le_bytes());
        assert_eq!(id(&simple), MessageId(29800));
        assert_eq!(
            decode(PortKind::Session, MessageId(29800), &simple)
                .unwrap_err()
                .error(),
            MigError::BadArguments
        );
        unknown.truncate(10);
        assert!(matches!(
            decode(PortKind::Session, MessageId(1), &unknown),
            Err(Rejection::Malformed(_))
        ));
    }

    #[test]
    fn the_connection_request_is_checked_like_the_stub() {
        let mut copy = forwarded(&recorded::NEW_CONNECTION_PORT, 9);
        copy[38] = Disposition::CopySend.into();
        let rejection = decode(PortKind::Session, MessageId(29800), &copy).unwrap_err();
        assert_eq!(rejection.error(), MigError::TypeError);
        // The array's count must match the message size, and the string must end.
        let mut long = forwarded(&recorded::NEW_CONNECTION_PORT, 9);
        long[52..56].copy_from_slice(&30u32.to_le_bytes());
        assert_eq!(
            decode(PortKind::Session, MessageId(29800), &long)
                .unwrap_err()
                .error(),
            MigError::BadArguments
        );
        let mut open = forwarded(&recorded::NEW_CONNECTION_PORT, 9);
        open[56..80].fill(b'x');
        assert_eq!(
            decode(PortKind::Session, MessageId(29800), &open)
                .unwrap_err()
                .error(),
            MigError::BadArguments
        );
    }

    #[test]
    fn the_fields_of_every_simple_fixed_size_request_cover_its_message() {
        use crate::routine::RequestSize;
        // Every such routine of the table, so one that is typed later is checked too: a request of zeros of the table's size
        // decodes, which it does not if the routine's fields are longer or shorter, and encodes to that size again.
        let mut typed = 0;
        for routine in &sugarplum_skylight_protocol_base::table::ROUTINES {
            let (RequestSize::Fixed(size), Some(false)) = (routine.size, routine.complex) else {
                continue;
            };
            let port = [PortKind::Service, PortKind::Session, PortKind::Connection]
                .into_iter()
                .find(|&port| served_on(port, routine.subsystem))
                .unwrap();
            let arguments = vec![0; size as usize - crate::message::HEADER_LEN];
            let request = MessageBuilder::request(routine.id).body(&arguments).build();
            let call = decode(port, routine.id, &request);
            let call = call.unwrap_or_else(|error| panic!("{size} bytes: {error}"));
            if let Some(encoded) = call.encode() {
                assert_eq!(encoded.len(), size as usize, "{}", routine.name);
                typed += 1;
            }
        }
        // 95 when this was written, by hand or with `request!`.
        assert!(typed >= 95, "only {typed} typed routines were checked");
    }

    #[test]
    fn every_id_is_decoded_by_one_enum_and_is_a_routine_of_the_server() {
        let mut ids = [
            Call::IDS,
            WindowCall::IDS,
            ConnectionCall::IDS,
            SpaceCall::IDS,
            BackingCall::IDS,
            SurfaceCall::IDS,
        ]
        .concat();
        for id in &ids {
            assert!(routine_by_id(*id).is_some(), "{id} is no routine");
        }
        let all = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all, "an id is decoded twice");
    }

    #[test]
    fn a_valid_routine_that_is_not_decoded_yet_is_unhandled() {
        // `GetWindowShmemReference` (29282): a valid 36-byte simple request on a connection port that nothing types.
        let request = MessageBuilder::request(MessageId(29282))
            .body(&[0; 12])
            .build();
        let Ok(Call::Unhandled(routine)) = decode(PortKind::Connection, MessageId(29282), &request)
        else {
            panic!("expected an unhandled routine");
        };
        assert_eq!(routine.name, "GetWindowShmemReference");
    }
}
