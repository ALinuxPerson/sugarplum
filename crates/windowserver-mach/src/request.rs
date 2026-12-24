//! The Mach requests the relay forwards, each decoded and handed to its handler.
//!
//! `sugarplum-mig` validates each request the way the server's stubs do and decodes the routines that
//! are written; this crate decides what to answer from the session state. A routine that is valid but
//! not written yet is answered `MIG_BAD_ID`, which makes the client's stub fail cleanly, and is logged by
//! name at `info` the first time each routine reaches each connection, after that at `debug`.

use sugarplum_mig::handshake::{
    GetCoreGraphicsServerVersionReply, GetSessionPortReply, NewConnectionPort,
};
use sugarplum_mig::message::{MigError, error_reply};
use sugarplum_mig::request::{self, Call, Rejection};
use sugarplum_mig::routine::{ReplyMessage, RequestMessage, routine_by_id};
use sugarplum_mig::session::{
    ArrayReply, GetAppearanceThemeReply, GetDebugOptionsReply, GetDevices,
    GetDockRectWithReasonReply, GetSpaceManagementModeReply, GetSystemUIHasRTLDirectionReply,
    GetWindowServerTimebaseReply, PackagesEnableConnectionOcclusionNotificationsReply,
    PackagesEnableConnectionWindowModificationNotificationsReply, RECORDED_DEVICES,
    ServerMightHaveAccelerationReply, SessionDeathWatchPortReply, SetConnectionNotifyInterests,
    SetGestureEventSubmask, SetProcessNotifyInterests, StatusReply, Word,
};
use sugarplum_mig::shmem::{GetRealtimeDisplayInfoShmemReply, Page};
use sugarplum_mig::window::{WordsReply, WordsRoutine};
use sugarplum_models::{ConnectionId, MessageId, Pid, PortHandle, PortKind, Seq};
use sugarplum_protocol::spaces::MANAGEMENT_MODE;
use sugarplum_protocol::{Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, Delivery, Effects};

use crate::{MachWindowServer, backing, connection, spaces, window};

/// A handler's answer: a reply payload, nothing for a routine that has no reply, or the error the error reply
/// carries.
pub(crate) type Answer = Result<Option<Vec<u8>>, MigError>;

/// How a routine was answered, for the log line the exploratory run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display(rename_all = "lowercase")]
pub(crate) enum Outcome {
    /// From the server's own state, or by an action on it.
    Answered,
    /// Kept on the connection, to drive events later.
    Stored,
    /// A stand-in: the content is not known yet.
    Provisional,
    /// Not written yet.
    Unhandled,
}

impl Outcome {
    const fn of(call: &Call) -> Self {
        match call {
            Call::GetSessionPort(_)
            | Call::GetCoreGraphicsServerVersion(_)
            | Call::NewConnectionPort(_)
            | Call::ConnectionGetPidAndVersion(_)
            | Call::SetFrontProcess(_)
            | Call::GetAppearanceTheme(_)
            | Call::GetSystemUIHasRTLDirection(_)
            | Call::ServerMightHaveAcceleration(_)
            | Call::GetSpaceManagementMode(_)
            | Call::GetDockRectWithReason(_)
            | Call::GetWindowServerTimebase(_)
            | Call::GetDebugOptions(_) => Self::Answered,
            Call::SetProcessNotifyInterests(_)
            | Call::SetConnectionNotifyInterests(_)
            | Call::SetNotifications(_)
            | Call::SetGestureEventSubmask(_)
            | Call::EnableWindowModificationNotifications(_)
            | Call::EnableOcclusionNotifications(_)
            | Call::CreateApplication(_) => Self::Stored,
            Call::GetEventShmem(_)
            | Call::GetDisplayShmem(_)
            | Call::GetRealtimeDisplayInfoShmem(_)
            | Call::SessionDeathWatchPort(_)
            | Call::GetDevices(_)
            | Call::GetDisplaySystemState(_) => Self::Provisional,
            Call::Window(call) => window::outcome(call),
            Call::Connection(call) => connection::outcome(call),
            Call::Spaces(call) => spaces::outcome(call),
            Call::Backing(call) => backing::outcome(call),
            Call::Unhandled(_) => Self::Unhandled,
        }
    }
}

/// The answer that carries a reply.
pub(crate) const fn reply(bytes: Vec<u8>) -> Answer {
    Ok(Some(bytes))
}

/// The answer of a routine whose reply is a success status and `N` words.
pub(crate) fn words<R: WordsRoutine, const N: usize>(words: [u32; N]) -> Answer {
    reply(ReplyMessage::encode(&WordsReply::<R, N>::new(words)))
}

/// The reply of a routine that returns only a status, success.
pub(crate) fn done<R: RequestMessage>() -> Answer {
    Ok(Some(ReplyMessage::encode(&StatusReply::<R>::success())))
}

impl<B: Backings> MachWindowServer<B> {
    /// Handle a Mach request the relay forwarded on `client`'s socket. `payload` holds the message and its
    /// out-of-line blob. The reply, if the request has a token, is in the returned effects.
    pub(crate) fn mach_request(
        &mut self,
        client: ConnectionId,
        header: Header,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
    ) -> Effects {
        let mut fx = Effects::default();
        // An id whose reply id overflows is no routine and gets no reply (none can be built).
        if msgh_id.checked_reply().is_none() {
            tracing::debug!(
                id = msgh_id.0,
                pid = header.pid.0,
                "Mach request with an impossible message id dropped"
            );
            return fx;
        }
        // Only `NewConnectionPort` comes on the session port on an app's own socket.
        if port == PortKind::Service
            || (port == PortKind::Session && msgh_id != NewConnectionPort::ID)
        {
            self.front_reports.note_relay(client);
        }
        let answer = self.mach_answer(client, header.pid, port, msgh_id, payload, &mut fx);
        self.settle(&mut fx);
        let reply = match answer {
            Ok(Some(reply)) => reply,
            Ok(None) => return fx,
            Err(error) => error_reply(msgh_id, error),
        };
        if header.seq == Seq::default() {
            return fx;
        }
        fx.deliveries.push(Delivery {
            to: client,
            pid: header.pid,
            message: ServerMessage::MachReply {
                token: header.seq,
                len: reply.len() as u32,
            },
            payload: reply,
        });
        fx
    }

    fn mach_answer(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        port: PortKind,
        msgh_id: MessageId,
        payload: &[u8],
        fx: &mut Effects,
    ) -> Answer {
        let call = request::decode(port, msgh_id, payload).map_err(|rejection| {
            match rejection {
                Rejection::UnknownId(id) => {
                    peer_warn!(self, client, "unknown Mach message id", id = id.0, port = ?port, pid = pid.0, "unknown Mach message id");
                }
                other => {
                    peer_warn!(self, client, "refused a Mach request", %other, id = msgh_id.0, pid = pid.0, "refused a Mach request")
                }
            }
            rejection.error()
        })?;
        // The connection port is the client's own: only the process that bound it may use it.
        if port == PortKind::Connection
            && !(self.server.is_registered(client) && self.server.identify(client, pid))
        {
            peer_warn!(
                self,
                client,
                "connection port of another pid",
                id = msgh_id.0,
                pid = pid.0,
                "request on a connection port not bound to this pid"
            );
            return Err(MigError::BadArguments);
        }
        // One line per request for the exploratory run's summary: first use, counts, and how each was answered.
        tracing::debug!(
            "mach routine={} id={} port={port:?} pid={} outcome={}",
            routine_by_id(msgh_id).map_or("?", |routine| routine.name),
            msgh_id,
            pid.0,
            Outcome::of(&call)
        );
        match call {
            Call::GetSessionPort(_) => reply(ReplyMessage::encode(&GetSessionPortReply)),
            Call::GetCoreGraphicsServerVersion(_) => reply(ReplyMessage::encode(
                &GetCoreGraphicsServerVersionReply::default(),
            )),
            Call::NewConnectionPort(new) => self.new_connection_port(client, pid, new).map(Some),
            Call::ConnectionGetPidAndVersion(ask) => {
                self.connection_get_pid_and_version(ask).map(Some)
            }
            // Shared pages: the relay makes them zeroed, because no field of any page is decoded yet.
            Call::GetEventShmem(_) => self.event_pages(client, pid, fx),
            Call::GetDisplayShmem(_) => self.display_pages(client, pid, fx),
            Call::GetRealtimeDisplayInfoShmem(_) => {
                let info = self
                    .page(client, pid, Page::RealtimeDisplayInfo, &[], fx)
                    .ok_or(MigError::BadArguments)?;
                reply(ReplyMessage::encode(&GetRealtimeDisplayInfoShmemReply {
                    info,
                }))
            }
            // Stored on the connection.
            Call::SetProcessNotifyInterests(SetProcessNotifyInterests { option, kinds }) => {
                if let Some(mach) = self.clients.mach_mut(client) {
                    mach.process_interests = (option, kinds);
                }
                done::<SetProcessNotifyInterests>()
            }
            Call::SetConnectionNotifyInterests(SetConnectionNotifyInterests { kinds }) => {
                if let Some(mach) = self.clients.mach_mut(client) {
                    mach.connection_interests = kinds;
                }
                done::<SetConnectionNotifyInterests>()
            }
            Call::SetGestureEventSubmask(SetGestureEventSubmask { mask }) => {
                if let Some(mach) = self.clients.mach_mut(client) {
                    mach.gesture_mask = mask;
                }
                done::<SetGestureEventSubmask>()
            }
            Call::EnableWindowModificationNotifications(switch) => {
                let Some(mach) = self.clients.mach_mut(client) else {
                    return Err(MigError::BadArguments);
                };
                mach.window_modification = switch.enable != Word(0);
                // True until a window of the connection has been modified, which nothing records yet.
                reply(ReplyMessage::encode(
                    &PackagesEnableConnectionWindowModificationNotificationsReply { value: true },
                ))
            }
            Call::EnableOcclusionNotifications(switch) => {
                let Some(mach) = self.clients.mach_mut(client) else {
                    return Err(MigError::BadArguments);
                };
                mach.occlusion = switch.enable != Word(0);
                // False until a window of the connection has been occluded, which nothing records yet.
                reply(ReplyMessage::encode(
                    &PackagesEnableConnectionOcclusionNotificationsReply { value: false },
                ))
            }
            Call::SetNotifications(set) => self.set_notifications(client, &set),
            // The process a client registers, and the front process.
            Call::CreateApplication(app) => self.create_application(client, pid, app),
            Call::SetFrontProcess(front) => self.set_front_process(client, pid, &front, fx),
            // Answered from state, as the Rust SkyLight overlay answers the matching call.
            Call::GetDockRectWithReason(_) => {
                let dock = self.server.dock_bounds();
                reply(ReplyMessage::encode(&GetDockRectWithReasonReply {
                    rect: dock.rect,
                    reason: dock.reason,
                    orientation: dock.orientation,
                }))
            }
            Call::GetSpaceManagementMode(_) => {
                reply(ReplyMessage::encode(&GetSpaceManagementModeReply {
                    mode: u64::from(MANAGEMENT_MODE),
                }))
            }
            Call::ServerMightHaveAcceleration(_) => {
                reply(ReplyMessage::encode(&ServerMightHaveAccelerationReply {
                    accelerated: false,
                }))
            }
            Call::GetAppearanceTheme(_) => reply(ReplyMessage::encode(&GetAppearanceThemeReply {
                theme: Word(0),
            })),
            Call::GetSystemUIHasRTLDirection(_) => {
                reply(ReplyMessage::encode(&GetSystemUIHasRTLDirectionReply {
                    rtl: false,
                }))
            }
            Call::GetWindowServerTimebase(_) => {
                reply(ReplyMessage::encode(&GetWindowServerTimebaseReply {
                    numerator: 1,
                    denominator: 1,
                }))
            }
            Call::GetDebugOptions(_) => reply(ReplyMessage::encode(&GetDebugOptionsReply {
                options: Word(0),
            })),
            // Provisional: the relay's session port dies with the relay, which ends the session here.
            Call::SessionDeathWatchPort(_) => {
                reply(ReplyMessage::encode(&SessionDeathWatchPortReply {
                    port: PortHandle::SESSION,
                }))
            }
            // Provisional: the Big Sur reference VM's device list, replayed as recorded.
            Call::GetDevices(_) => reply(ReplyMessage::encode(&ArrayReply::<GetDevices>::new(
                RECORDED_DEVICES,
            ))),
            Call::GetDisplaySystemState(ask) => self.display_state(pid, ask),
            Call::Window(call) => self.window_call(client, pid, call, fx),
            Call::Connection(call) => self.connection_call(client, pid, call, fx),
            Call::Spaces(call) => self.space_call(&call),
            Call::Backing(call) => self.backing_call(client, pid, call, fx),
            Call::Unhandled(routine) => {
                let (name, id, pid) = (routine.name, routine.id, pid.0);
                if self.clients.first_unhandled(client, id) {
                    tracing::info!("unhandled routine={name} id={id} port={port:?} pid={pid}");
                } else {
                    tracing::debug!("unhandled routine={name} id={id} port={port:?} pid={pid}");
                }
                Err(MigError::BadId)
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use sugarplum_mig::connection::SessionUser;
    use sugarplum_mig::handshake::{ClientFlags, GetSessionPort};
    use sugarplum_mig::message::{Message, MessageBuilder};
    use sugarplum_models::DesktopSize;
    use sugarplum_protocol::ClientMessage;
    use sugarplum_windowserver_base::{Config, WindowKey};

    use super::*;

    pub(crate) struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    pub(crate) fn server() -> MachWindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::default(),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        MachWindowServer::new(config, SessionUser::default(), NoPixels)
    }

    pub(crate) fn header(pid: u32, token: u32) -> Header {
        Header {
            pid: Pid(pid),
            seq: Seq(token),
        }
    }

    pub(crate) fn new_connection(bundle: &str) -> Vec<u8> {
        RequestMessage::encode(&NewConnectionPort {
            event_port: PortHandle(3),
            bundle: bundle.into(),
            flags: ClientFlags([0, 0, 1]),
        })
    }

    /// Send a request and return the one reply payload, as the relay would receive it.
    pub(crate) fn call(
        server: &mut MachWindowServer<NoPixels>,
        client: ConnectionId,
        who: Header,
        port: PortKind,
        payload: &[u8],
    ) -> Vec<u8> {
        let id = Message::parse(payload).unwrap().header.id;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: id,
            len: payload.len() as u32,
        };
        let mut fx = server.handle(client, who, message, payload);
        let [delivery] = &mut fx.deliveries[..] else {
            panic!("expected one reply, got {:?}", fx.deliveries);
        };
        assert!(matches!(
            delivery.message,
            ServerMessage::MachReply { token, len }
                if token == who.seq && len as usize == delivery.payload.len()
        ));
        std::mem::take(&mut delivery.payload)
    }

    pub(crate) fn retcode(reply: &[u8]) -> i32 {
        i32::from_le_bytes(reply[32..36].try_into().unwrap())
    }

    pub(crate) fn code(error: MigError) -> i32 {
        error.into()
    }

    /// All the deliveries a Mach request leads to, in order.
    pub(crate) fn effects(
        server: &mut MachWindowServer<NoPixels>,
        client: ConnectionId,
        who: Header,
        port: PortKind,
        payload: &[u8],
    ) -> Effects {
        let id = Message::parse(payload).unwrap().header.id;
        let message = ClientMessage::MachRequest {
            port,
            msgh_id: id,
            len: payload.len() as u32,
        };
        server.handle(client, who, message, payload)
    }

    /// A client of pid `pid` on a new socket, connected as `NewConnectionPort` connects it.
    pub(crate) fn mach_client(server: &mut MachWindowServer<NoPixels>, pid: u32) -> ConnectionId {
        let socket = server.connect().unwrap();
        let _ = call(
            server,
            socket,
            header(pid, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        socket
    }

    #[test]
    fn refused_requests_get_the_error_reply_with_the_right_id() {
        let mut server = server();
        let control = server.connect().unwrap();
        let reply = call(
            &mut server,
            control,
            header(300, 5),
            PortKind::Session,
            &MessageBuilder::request(MessageId(40000)).build(),
        );
        assert_eq!((reply.len(), retcode(&reply)), (36, code(MigError::BadId)));
        assert_eq!(&reply[20..24], &40100i32.to_le_bytes());
        let reply = call(
            &mut server,
            control,
            header(300, 6),
            PortKind::Connection,
            &RequestMessage::encode(&GetSessionPort),
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadId),
            "a routine on the wrong port"
        );
    }

    #[test]
    fn a_request_without_a_token_gets_no_reply() {
        let mut server = server();
        let control = server.connect().unwrap();
        let payload = RequestMessage::encode(&GetSessionPort);
        let message = ClientMessage::MachRequest {
            port: PortKind::Service,
            msgh_id: GetSessionPort::ID,
            len: payload.len() as u32,
        };
        let fx = server.handle(control, header(300, 0), message, &payload);
        assert!(fx.deliveries.is_empty());
    }

    #[test]
    fn connection_port_requests_need_the_bound_pid() {
        let mut server = server();
        let socket = server.connect().unwrap();
        // A per-connection routine that is a valid 24-byte simple request.
        let request = MessageBuilder::request(MessageId(29200)).build();
        let reply = call(
            &mut server,
            socket,
            header(9, 1),
            PortKind::Connection,
            &request,
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadArguments),
            "not bound yet"
        );
        let _ = call(
            &mut server,
            socket,
            header(9, 2),
            PortKind::Session,
            &new_connection("a"),
        );
        let reply = call(
            &mut server,
            socket,
            header(10, 3),
            PortKind::Connection,
            &request,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments), "another pid");
        let reply = call(
            &mut server,
            socket,
            header(9, 4),
            PortKind::Connection,
            &request,
        );
        assert_eq!(
            retcode(&reply),
            code(MigError::BadId),
            "bound, and the routine is not written yet"
        );
    }

    #[test]
    fn unhandled_routines_are_answered_with_bad_id_and_remembered_by_name() {
        let mut server = server();
        let socket = server.connect().unwrap();
        // `ReleaseEventTap` (29830), a valid 36-byte simple request on the session port that is not written yet.
        let request = MessageBuilder::request(MessageId(29830))
            .body(&[0; 12])
            .build();
        for token in 1..=2 {
            let reply = call(
                &mut server,
                socket,
                header(7, token),
                PortKind::Session,
                &request,
            );
            assert_eq!(retcode(&reply), code(MigError::BadId));
            assert_eq!(&reply[20..24], &29930i32.to_le_bytes());
        }
        assert!(
            !server.clients.first_unhandled(socket, MessageId(29830)),
            "already seen"
        );
        assert!(server.clients.first_unhandled(socket, MessageId(29807)));
    }
}
