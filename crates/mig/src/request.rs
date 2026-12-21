//! Validating a request the way the server's stubs do, and returning it typed.

use sugarplum_models::{MessageId, PortKind};

use crate::connection::ConnectionCall;
use crate::handshake::{
    ConnectionGetPidAndVersion, GetCoreGraphicsServerVersion, GetSessionPort, NewConnectionPort,
};
use crate::message::{Message, MessageError, MigError};
use crate::routine::{RequestMessage, Routine, routine_by_id, served_on};
use crate::session::{
    CreateApplication, GetAppearanceTheme, GetDebugOptions, GetDevices, GetDisplaySystemState,
    GetDockRectWithReason, GetSpaceManagementMode, GetSystemUIHasRTLDirection,
    GetWindowServerTimebase, PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, ServerMightHaveAcceleration,
    SessionDeathWatchPort, SetConnectionNotifyInterests, SetFrontProcess, SetGestureEventSubmask,
    SetNotifications, SetProcessNotifyInterests,
};
use crate::shmem::{GetDisplayShmem, GetEventShmem, GetRealtimeDisplayInfoShmem};
use crate::window::WindowCall;

/// A request that passed the generic checks.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    /// `GetSessionPort`.
    GetSessionPort(GetSessionPort),
    /// `GetCoreGraphicsServerVersion`.
    GetCoreGraphicsServerVersion(GetCoreGraphicsServerVersion),
    /// `NewConnectionPort`.
    NewConnectionPort(NewConnectionPort),
    /// `ConnectionGetPIDAndVersion`.
    ConnectionGetPidAndVersion(ConnectionGetPidAndVersion),
    /// `GetEventShmem`.
    GetEventShmem(GetEventShmem),
    /// `GetDisplayShmem`.
    GetDisplayShmem(GetDisplayShmem),
    /// `GetRealtimeDisplayInfoShmem`.
    GetRealtimeDisplayInfoShmem(GetRealtimeDisplayInfoShmem),
    /// `SetProcessNotifyInterests`.
    SetProcessNotifyInterests(SetProcessNotifyInterests),
    /// `SetConnectionNotifyInterests`.
    SetConnectionNotifyInterests(SetConnectionNotifyInterests),
    /// `SetNotifications`.
    SetNotifications(SetNotifications),
    /// `SetGestureEventSubmask`.
    SetGestureEventSubmask(SetGestureEventSubmask),
    /// `PackagesEnableConnectionWindowModificationNotifications`.
    EnableWindowModificationNotifications(PackagesEnableConnectionWindowModificationNotifications),
    /// `PackagesEnableConnectionOcclusionNotifications`.
    EnableOcclusionNotifications(PackagesEnableConnectionOcclusionNotifications),
    /// `CreateApplication`.
    CreateApplication(CreateApplication),
    /// `SetFrontProcess`.
    SetFrontProcess(SetFrontProcess),
    /// `GetAppearanceTheme`.
    GetAppearanceTheme(GetAppearanceTheme),
    /// `GetSystemUIHasRTLDirection`.
    GetSystemUIHasRTLDirection(GetSystemUIHasRTLDirection),
    /// `ServerMightHaveAcceleration`.
    ServerMightHaveAcceleration(ServerMightHaveAcceleration),
    /// `GetSpaceManagementMode`.
    GetSpaceManagementMode(GetSpaceManagementMode),
    /// `GetDockRectWithReason`.
    GetDockRectWithReason(GetDockRectWithReason),
    /// `GetWindowServerTimebase`.
    GetWindowServerTimebase(GetWindowServerTimebase),
    /// `GetDebugOptions`.
    GetDebugOptions(GetDebugOptions),
    /// `SessionDeathWatchPort`.
    SessionDeathWatchPort(SessionDeathWatchPort),
    /// `GetDevices`.
    GetDevices(GetDevices),
    /// `GetDisplaySystemState`.
    GetDisplaySystemState(GetDisplaySystemState),
    /// A window routine, see [`window`](crate::window).
    Window(WindowCall),
    /// A connection-level routine, see [`connection`](crate::connection).
    Connection(ConnectionCall),
    /// A routine the server has, valid in size and shape, that is not decoded yet.
    Unhandled(&'static Routine),
}

impl Call {
    /// The request as the relay forwards it, or `None` for a routine that is not decoded ([`Call::Unhandled`]).
    #[must_use]
    pub fn encode(&self) -> Option<Vec<u8>> {
        match self {
            Self::GetSessionPort(request) => Some(request.encode()),
            Self::GetCoreGraphicsServerVersion(request) => Some(request.encode()),
            Self::NewConnectionPort(request) => Some(request.encode()),
            Self::ConnectionGetPidAndVersion(request) => Some(request.encode()),
            Self::GetEventShmem(request) => Some(request.encode()),
            Self::GetDisplayShmem(request) => Some(request.encode()),
            Self::GetRealtimeDisplayInfoShmem(request) => Some(request.encode()),
            Self::SetProcessNotifyInterests(request) => Some(request.encode()),
            Self::SetConnectionNotifyInterests(request) => Some(request.encode()),
            Self::SetNotifications(request) => Some(request.encode()),
            Self::SetGestureEventSubmask(request) => Some(request.encode()),
            Self::EnableWindowModificationNotifications(request) => Some(request.encode()),
            Self::EnableOcclusionNotifications(request) => Some(request.encode()),
            Self::CreateApplication(request) => Some(request.encode()),
            Self::SetFrontProcess(request) => Some(request.encode()),
            Self::GetAppearanceTheme(request) => Some(request.encode()),
            Self::GetSystemUIHasRTLDirection(request) => Some(request.encode()),
            Self::ServerMightHaveAcceleration(request) => Some(request.encode()),
            Self::GetSpaceManagementMode(request) => Some(request.encode()),
            Self::GetDockRectWithReason(request) => Some(request.encode()),
            Self::GetWindowServerTimebase(request) => Some(request.encode()),
            Self::GetDebugOptions(request) => Some(request.encode()),
            Self::SessionDeathWatchPort(request) => Some(request.encode()),
            Self::GetDevices(request) => Some(request.encode()),
            Self::GetDisplaySystemState(request) => Some(request.encode()),
            Self::Window(call) => Some(call.encode()),
            Self::Connection(call) => Some(call.encode()),
            Self::Unhandled(_) => None,
        }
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
    let arguments = |error| Rejection::Arguments {
        routine: routine.name,
        error,
    };
    Ok(match frame_id {
        GetSessionPort::ID => {
            Call::GetSessionPort(GetSessionPort::decode(&message).map_err(arguments)?)
        }
        GetCoreGraphicsServerVersion::ID => Call::GetCoreGraphicsServerVersion(
            GetCoreGraphicsServerVersion::decode(&message).map_err(arguments)?,
        ),
        NewConnectionPort::ID => {
            Call::NewConnectionPort(NewConnectionPort::decode(&message).map_err(arguments)?)
        }
        ConnectionGetPidAndVersion::ID => Call::ConnectionGetPidAndVersion(
            ConnectionGetPidAndVersion::decode(&message).map_err(arguments)?,
        ),
        GetEventShmem::ID => {
            Call::GetEventShmem(GetEventShmem::decode(&message).map_err(arguments)?)
        }
        GetDisplayShmem::ID => {
            Call::GetDisplayShmem(GetDisplayShmem::decode(&message).map_err(arguments)?)
        }
        GetRealtimeDisplayInfoShmem::ID => Call::GetRealtimeDisplayInfoShmem(
            GetRealtimeDisplayInfoShmem::decode(&message).map_err(arguments)?,
        ),
        SetProcessNotifyInterests::ID => Call::SetProcessNotifyInterests(
            SetProcessNotifyInterests::decode(&message).map_err(arguments)?,
        ),
        SetConnectionNotifyInterests::ID => Call::SetConnectionNotifyInterests(
            SetConnectionNotifyInterests::decode(&message).map_err(arguments)?,
        ),
        SetNotifications::ID => {
            Call::SetNotifications(SetNotifications::decode(&message).map_err(arguments)?)
        }
        SetGestureEventSubmask::ID => Call::SetGestureEventSubmask(
            SetGestureEventSubmask::decode(&message).map_err(arguments)?,
        ),
        PackagesEnableConnectionWindowModificationNotifications::ID => {
            Call::EnableWindowModificationNotifications(
                PackagesEnableConnectionWindowModificationNotifications::decode(&message)
                    .map_err(arguments)?,
            )
        }
        PackagesEnableConnectionOcclusionNotifications::ID => Call::EnableOcclusionNotifications(
            PackagesEnableConnectionOcclusionNotifications::decode(&message).map_err(arguments)?,
        ),
        CreateApplication::ID => {
            Call::CreateApplication(CreateApplication::decode(&message).map_err(arguments)?)
        }
        SetFrontProcess::ID => {
            Call::SetFrontProcess(SetFrontProcess::decode(&message).map_err(arguments)?)
        }
        GetAppearanceTheme::ID => {
            Call::GetAppearanceTheme(GetAppearanceTheme::decode(&message).map_err(arguments)?)
        }
        GetSystemUIHasRTLDirection::ID => Call::GetSystemUIHasRTLDirection(
            GetSystemUIHasRTLDirection::decode(&message).map_err(arguments)?,
        ),
        ServerMightHaveAcceleration::ID => Call::ServerMightHaveAcceleration(
            ServerMightHaveAcceleration::decode(&message).map_err(arguments)?,
        ),
        GetSpaceManagementMode::ID => Call::GetSpaceManagementMode(
            GetSpaceManagementMode::decode(&message).map_err(arguments)?,
        ),
        GetDockRectWithReason::ID => {
            Call::GetDockRectWithReason(GetDockRectWithReason::decode(&message).map_err(arguments)?)
        }
        GetWindowServerTimebase::ID => Call::GetWindowServerTimebase(
            GetWindowServerTimebase::decode(&message).map_err(arguments)?,
        ),
        GetDebugOptions::ID => {
            Call::GetDebugOptions(GetDebugOptions::decode(&message).map_err(arguments)?)
        }
        SessionDeathWatchPort::ID => {
            Call::SessionDeathWatchPort(SessionDeathWatchPort::decode(&message).map_err(arguments)?)
        }
        GetDevices::ID => Call::GetDevices(GetDevices::decode(&message).map_err(arguments)?),
        GetDisplaySystemState::ID => {
            Call::GetDisplaySystemState(GetDisplaySystemState::decode(&message).map_err(arguments)?)
        }
        _ => {
            if let Some(call) = WindowCall::decode(frame_id, &message) {
                Call::Window(call.map_err(arguments)?)
            } else if let Some(call) = ConnectionCall::decode(frame_id, &message) {
                Call::Connection(call.map_err(arguments)?)
            } else {
                Call::Unhandled(routine)
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, Pid, PortHandle};

    use super::*;
    use crate::handshake::{
        ClientFlags, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
        GetSessionPortReply, NewConnectionPortReply, UnknownWord,
    };
    use crate::message::{Disposition, MessageBuilder, encode_request};
    use crate::routine::ReplyMessage;

    /// Requests as Big Sur's WindowServer received them (recording `goal27-mig-paired`, the hex of each
    /// kernel-delivered message), and the replies it built.
    mod recorded {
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
    fn a_valid_routine_that_is_not_decoded_yet_is_unhandled() {
        // `GetWindowBackingInfo` (29283): a valid 36-byte simple request on a connection port, left for the backing increment.
        let request = MessageBuilder::request(MessageId(29283))
            .body(&[0; 12])
            .build();
        let Ok(Call::Unhandled(routine)) = decode(PortKind::Connection, MessageId(29283), &request)
        else {
            panic!("expected an unhandled routine");
        };
        assert_eq!(routine.name, "GetWindowBackingInfo");
    }
}
