//! The half of WindowServer that Apple's SkyLight talks to, with no I/O: [`MachWindowServer`], which wraps the state machine
//! both protocols share ([`sugarplum_windowserver_base::WindowServer`]) with what only Mach clients have.
//!
//! This file has the handlers for Mach requests the relay forwards: Big Sur's SkyLight asking WindowServer for a
//! session, a connection, and who a connection is.
//!
//! `sugarplum-mig` validates each request the way the server's stubs do and decodes the routines that
//! are written; this crate decides what to answer from the session state. A routine that is valid but
//! not written yet is answered `MIG_BAD_ID`, which makes the client's stub fail cleanly, and is logged by
//! name at `info` the first time each routine reaches each connection, after that at `debug`.

#![forbid(unsafe_code)]

/// Log a warning a peer can trigger: the first of each kind on a connection at `warn`, the repeats at `debug`.
macro_rules! peer_warn {
    ($server:expr, $client:expr, $kind:literal, $($rest:tt)+) => {
        if $server.clients.first_warning($client, $kind) {
            tracing::warn!($($rest)+);
        } else {
            tracing::debug!($($rest)+);
        }
    };
}

mod backing;
mod calls;
mod connection;
mod events;
mod front_report;
mod hot_keys;
mod key_translation;
pub mod limits;
mod memory;
mod ordering;
mod presenter;
mod server;
mod spaces;
pub mod uchr;
mod window_state;
mod windows;

pub use connection::{Application, MachConnection, StructuralRegion};
pub use front_report::FRONT_REPORT_TIMEOUT;
pub use server::MachWindowServer;
pub use window_state::MachWindow;

use backing::ClientBacking;
use calls::ColorSpaces;
use memory::Memory;

use sugarplum_mig::handshake::{
    ConnectionGetPidAndVersion, ConnectionGetPidAndVersionReply, GetCoreGraphicsServerVersionReply,
    GetSessionPortReply, NewConnectionPort, NewConnectionPortReply, UnknownWord,
};
use sugarplum_mig::message::{MigError, error_reply};
use sugarplum_mig::request::{self, Call, Rejection};
use sugarplum_mig::routine::{ReplyMessage, RequestMessage, routine_by_id};
use sugarplum_mig::session::{
    ArrayReply, CreateApplication, GetAppearanceThemeReply, GetDebugOptionsReply, GetDevices,
    GetDisplaySystemState, GetDockRectWithReasonReply, GetSpaceManagementModeReply,
    GetSystemUIHasRTLDirectionReply, GetWindowServerTimebaseReply,
    PackagesEnableConnectionOcclusionNotificationsReply,
    PackagesEnableConnectionWindowModificationNotificationsReply, RECORDED_DEVICES,
    ServerMightHaveAccelerationReply, SessionDeathWatchPortReply, SetConnectionNotifyInterests,
    SetFrontProcess, SetGestureEventSubmask, SetNotifications, SetNotificationsReply,
    SetProcessNotifyInterests, StatusReply, Word, display_system_state,
};
use sugarplum_mig::shmem::{
    GetDisplayShmemReply, GetEventShmemReply, GetRealtimeDisplayInfoShmemReply, Page,
};
use sugarplum_mig::window::{WordsReply, WordsRoutine};
use sugarplum_models::{
    ConnectionId, FrontOptions, MessageId, Pid, PortHandle, PortKind, ProcessSerialNumber,
    ReturnCode, Seq,
};
use sugarplum_protocol::spaces::MANAGEMENT_MODE;
use sugarplum_protocol::{Header, ServerMessage};
use sugarplum_windowserver_base::{Backings, BufferOwner, Delivery, Effects};

/// A handler's answer: a reply payload, nothing for a routine that has no reply, or the error the error reply
/// carries.
type Answer = Result<Option<Vec<u8>>, MigError>;

/// How a routine was answered, for the log line the exploratory run reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
#[display(rename_all = "lowercase")]
enum Outcome {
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
            Call::Window(call) => windows::outcome(call),
            Call::Connection(call) => calls::outcome(call),
            Call::Spaces(call) => spaces::outcome(call),
            Call::Backing(call) => backing::outcome(call),
            Call::Unhandled(_) => Self::Unhandled,
        }
    }
}

/// The answer that carries a reply.
const fn reply(bytes: Vec<u8>) -> Answer {
    Ok(Some(bytes))
}

/// The answer of a routine whose reply is a success status and `N` words.
fn words<R: WordsRoutine, const N: usize>(words: [u32; N]) -> Answer {
    reply(ReplyMessage::encode(&WordsReply::<R, N>::new(words)))
}

/// The reply of a routine that returns only a status, success.
fn done<R: RequestMessage>() -> Answer {
    Ok(Some(ReplyMessage::encode(&StatusReply::<R>::success())))
}

const PROC_NOT_FOUND: ReturnCode = ReturnCode::PROC_NOT_FOUND;
const PARAM_ERR: ReturnCode = ReturnCode::PARAM_ERR;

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
                RECORDED_DEVICES.to_vec(),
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

    /// `GetEventShmem`: the process's two event pages.
    fn event_pages(&mut self, client: ConnectionId, pid: Pid, fx: &mut Effects) -> Answer {
        let scoreboard = self.page(client, pid, Page::EventScoreboard, &[], fx);
        let event_source = self.page(client, pid, Page::EventSource, &[], fx);
        let (Some(scoreboard), Some(event_source)) = (scoreboard, event_source) else {
            return Err(MigError::BadArguments);
        };
        reply(ReplyMessage::encode(&GetEventShmemReply {
            scoreboard,
            event_source,
        }))
    }

    /// `GetDisplayShmem`: the process's three display pages.
    fn display_pages(&mut self, client: ConnectionId, pid: Pid, fx: &mut Effects) -> Answer {
        let state = self.page(client, pid, Page::DisplayState, &[], fx);
        let read_only_info = self.page(client, pid, Page::DisplayReadOnlyInfo, &[], fx);
        let callbacks = self.page(client, pid, Page::DisplayCallbacks, &[], fx);
        let (Some(state), Some(read_only_info), Some(callbacks)) =
            (state, read_only_info, callbacks)
        else {
            return Err(MigError::BadArguments);
        };
        reply(ReplyMessage::encode(&GetDisplayShmemReply {
            state,
            read_only_info,
            callbacks,
        }))
    }

    /// `SetNotifications`: change the notification word of the sender's own application.
    fn set_notifications(&mut self, client: ConnectionId, set: &SetNotifications) -> Answer {
        let Some((owner, _)) = self.clients.application(set.psn) else {
            return reply(ReplyMessage::encode(&SetNotificationsReply {
                status: PROC_NOT_FOUND,
                word: Word(0),
            }));
        };
        if owner != client {
            return reply(ReplyMessage::encode(&SetNotificationsReply {
                status: PARAM_ERR,
                word: Word(0),
            }));
        }
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        mach.notifications = set.apply(mach.notifications);
        reply(ReplyMessage::encode(&SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: mach.notifications,
        }))
    }

    /// `GetDisplaySystemState`. The client sends the seed of the state it has cached. Equal to ours: nothing changed, an
    /// empty array. Otherwise the state, which is the reference VM's recorded one with our seed in it.
    fn display_state(&self, pid: Pid, ask: GetDisplaySystemState) -> Answer {
        let cached = u64::from(ask.first.0) | (u64::from(ask.second.0) << 32);
        let full = cached != self.display_seed;
        tracing::debug!(
            "display system state pid={} cached_seed={cached} seed={} answer={}",
            pid.0,
            self.display_seed,
            if full { "full" } else { "unchanged" }
        );
        let state = if full {
            display_system_state(self.display_seed)
        } else {
            Vec::new()
        };
        reply(ReplyMessage::encode(
            &ArrayReply::<GetDisplaySystemState>::new(state),
        ))
    }

    /// Register the sender as a client with the steps `Connect` takes ([`WindowServer::register`](sugarplum_windowserver_base::WindowServer::register)),
    /// keeping what it named besides its process. The connection id is the socket's [`ConnectionId`], nonzero
    /// and never repeated between sockets of either protocol.
    fn new_connection_port(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        new: NewConnectionPort,
    ) -> Result<Vec<u8>, MigError> {
        let NewConnectionPort {
            event_port,
            bundle,
            flags,
        } = new;
        if pid == Pid::default() {
            peer_warn!(self, client, "NewConnectionPort without a pid", %bundle, "NewConnectionPort without a sender pid");
            return Err(MigError::BadArguments);
        }
        // A socket is one connection: a second `NewConnectionPort` on it is refused.
        // Its readback library draws the windows into buffer files and learns only from `WindowGone` that one is gone, so
        // the server removes them.
        if self.server.is_registered(client)
            || !self.server.register(client, pid, BufferOwner::Server)
        {
            peer_warn!(self, client, "NewConnectionPort on a bound socket", %bundle, pid = pid.0, "NewConnectionPort on a bound socket");
            return Err(MigError::BadArguments);
        }
        self.clients
            .set_mach(client, pid, bundle.clone(), event_port);
        self.front_reports.note_connection(client);
        tracing::info!(pid = pid.0, cid = client.0, %bundle, ?flags, "Mach connection");
        Ok(ReplyMessage::encode(&NewConnectionPortReply {
            cid: client,
        }))
    }

    /// The process of a connection, for any connection that is bound. An unknown one gets
    /// [`MigError::BadArguments`], as the stub gives.
    fn connection_get_pid_and_version(
        &self,
        ask: ConnectionGetPidAndVersion,
    ) -> Result<Vec<u8>, MigError> {
        let pid = self
            .server
            .pid_of(ask.cid)
            .filter(|_| self.server.is_registered(ask.cid))
            .ok_or(MigError::BadArguments)?;
        Ok(ReplyMessage::encode(&ConnectionGetPidAndVersionReply {
            pid,
            version: UnknownWord(0),
        }))
    }

    /// Record the application a client registers. The stub refuses a pid that is not the connection's.
    fn create_application(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        app: CreateApplication,
    ) -> Answer {
        // The psn is chosen by the client (LaunchServices hands them out): in the four recordings it is `0:N*0x1001` with N
        // counting up by one for each application that registers, unrelated to pid or connection, so the server cannot derive
        // it. It checks only that the psn is none of the reserved values and not another connection's.
        let reserved = app.psn.high == 0 && app.psn.low <= ProcessSerialNumber::CURRENT_PROCESS.low;
        if app.pid != pid
            || reserved
            || self
                .clients
                .application(app.psn)
                .is_some_and(|(owner, _)| owner != client)
        {
            peer_warn!(self, client, "CreateApplication refused", pid = pid.0, app_pid = app.pid.0, psn = %app.psn, "CreateApplication refused");
            return Err(MigError::BadArguments);
        }
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        tracing::info!(pid = pid.0, psn = %app.psn, name = %app.name, "Mach application");
        mach.application = Some(crate::Application {
            psn: app.psn,
            name: app.name,
        });
        done::<CreateApplication>()
    }

    /// Make a registered process the front process, through the function the socket protocol's
    /// `ActivatePid` calls. `kCurrentProcess` names the sender, as in the overlay's `_SLPSSetFrontProcessWithOptions`.
    fn set_front_process(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        front: &SetFrontProcess,
        fx: &mut Effects,
    ) -> Answer {
        let target = if front.psn == ProcessSerialNumber::CURRENT_PROCESS {
            pid
        } else {
            let Some((_, target)) = self.clients.application(front.psn) else {
                peer_warn!(self, client, "SetFrontProcess for an unknown process", cid = client.0, psn = %front.psn, "SetFrontProcess for an unknown process");
                // `procNotFound` is the Carbon status for a psn nobody registered (as `SetNotifications` answers it), not a
                // MIG error.
                return Ok(Some(sugarplum_mig::message::status_reply(
                    SetFrontProcess::ID,
                    PROC_NOT_FOUND,
                )));
            };
            target
        };
        let changed = self.server.request_activation(
            pid,
            target,
            FrontOptions::from_bits_retain(front.options.0),
            fx,
        );
        fx.redraw |= changed;
        done::<SetFrontProcess>()
    }
}

#[cfg(test)]
mod tests {
    use rustc_hash::FxHashMap;
    use sugarplum_mig::connection::SessionUser;
    use sugarplum_mig::handshake::{ClientFlags, GetCoreGraphicsServerVersion, GetSessionPort};
    use sugarplum_mig::message::{Descriptor, Disposition, Message, MessageBuilder};
    use sugarplum_mig::routine::RequestMessage;
    use sugarplum_models::{DesktopSize, MemoryAccess, PortHandle};
    use sugarplum_protocol::ClientMessage;

    use super::*;
    use sugarplum_windowserver_base::{Config, WindowKey};

    struct NoPixels;

    impl Backings for NoPixels {
        fn map(&mut self, _: WindowKey) {}
        fn unmap(&mut self, _: WindowKey) {}
        fn store(&mut self, _: WindowKey, _: sugarplum_models::PixelSize, _: u32, _: &[u8]) {}
        fn pixels(&self, _: WindowKey) -> Option<&[u8]> {
            None
        }
    }

    fn server() -> MachWindowServer<NoPixels> {
        let config = Config {
            desktop: DesktopSize::new(1280, 800),
            scale: sugarplum_models::DisplayScale::default(),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        MachWindowServer::new(config, SessionUser::default(), NoPixels)
    }

    fn header(pid: u32, token: u32) -> Header {
        Header {
            pid: Pid(pid),
            seq: Seq(token),
        }
    }

    fn new_connection(bundle: &str) -> Vec<u8> {
        RequestMessage::encode(&NewConnectionPort {
            event_port: PortHandle(3),
            bundle: bundle.into(),
            flags: ClientFlags([0, 0, 1]),
        })
    }

    /// Send a request and return the one reply payload, as the relay would receive it.
    fn call(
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

    fn retcode(reply: &[u8]) -> i32 {
        i32::from_le_bytes(reply[32..36].try_into().unwrap())
    }

    fn code(error: MigError) -> i32 {
        error.into()
    }

    #[test]
    fn the_session_routines_answer_with_the_reserved_session_handle() {
        let mut server = server();
        let control = server.connect().unwrap();
        let who = header(300, 1);
        let reply = call(
            &mut server,
            control,
            who,
            PortKind::Service,
            &RequestMessage::encode(&GetSessionPort),
        );
        assert_eq!(reply, ReplyMessage::encode(&GetSessionPortReply));
        let reply = call(
            &mut server,
            control,
            who,
            PortKind::Session,
            &RequestMessage::encode(&GetCoreGraphicsServerVersion),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&GetCoreGraphicsServerVersionReply::default())
        );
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
    fn a_connection_is_bound_and_answers_for_its_pid() {
        let mut server = server();
        let control = server.connect().unwrap();
        let socket = server.connect().unwrap();
        let reply = call(
            &mut server,
            socket,
            header(0x39c, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&NewConnectionPortReply { cid: socket })
        );
        let message = Message::parse(&reply).unwrap();
        assert_eq!(
            message.descriptors,
            [Descriptor::Port {
                handle: PortHandle::CONNECTION,
                disposition: Disposition::MakeSend
            }]
        );
        assert_eq!(server.server().pid_of(socket), Some(Pid(0x39c)));
        assert!(server.server().is_registered(socket));
        assert_eq!(server.bundle_of(socket), Some("com.apple.calculator"));
        assert_eq!(server.event_port_of(socket), Some(PortHandle(3)));

        // The control socket asks about it on the session port, as SLSConnectionGetPID does.
        let ask = RequestMessage::encode(&ConnectionGetPidAndVersion { cid: socket });
        let reply = call(
            &mut server,
            control,
            header(0x1234, 2),
            PortKind::Session,
            &ask,
        );
        assert_eq!(
            reply,
            ConnectionGetPidAndVersionReply {
                pid: Pid(0x39c),
                version: UnknownWord(0)
            }
            .encode()
        );

        // An unknown connection is a MIG error, and so is binding a socket twice.
        let unknown = RequestMessage::encode(&ConnectionGetPidAndVersion {
            cid: ConnectionId(0xdead),
        });
        let reply = call(
            &mut server,
            control,
            header(1, 3),
            PortKind::Session,
            &unknown,
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        let reply = call(
            &mut server,
            socket,
            header(0x39c, 4),
            PortKind::Session,
            &new_connection("x"),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        // A different pid on a socket that already named one is refused too.
        let other = server.connect().unwrap();
        assert!(server.identify(other, Pid(5)));
        let reply = call(
            &mut server,
            other,
            header(6, 5),
            PortKind::Session,
            &new_connection("x"),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
    }

    #[test]
    fn a_connection_port_descriptor_must_be_a_moved_send_right() {
        let mut server = server();
        let socket = server.connect().unwrap();
        let mut new = new_connection("com.apple.calculator");
        new[38] = Disposition::CopySend.into();
        let reply = call(&mut server, socket, header(9, 1), PortKind::Session, &new);
        assert_eq!(retcode(&reply), code(MigError::TypeError));
        assert!(!server.server().is_registered(socket));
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

    #[test]
    fn mach_and_socket_clients_share_the_session_and_leave_with_their_socket() {
        let mut server = server();
        let mach = server.connect().unwrap();
        let socket = server.connect().unwrap();
        let fx = server.handle(socket, header(20, 1), ClientMessage::Connect, &[]);
        assert!(!fx.deliveries.is_empty());
        let _ = call(
            &mut server,
            mach,
            header(30, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        let registered: FxHashMap<_, _> = server.server().registered().collect();
        assert_eq!(
            registered,
            FxHashMap::from_iter([(socket, Pid(20)), (mach, Pid(30))])
        );
        assert!(server.server().is_connected(Pid(30)));

        // The relay closes the per-connection socket: the server forgets the client.
        let _ = server.disconnect(mach);
        assert!(!server.clients.contains(mach));
        assert!(!server.server().is_connected(Pid(30)));
        let registered: Vec<_> = server.server().registered().collect();
        assert_eq!(registered, [(socket, Pid(20))]);
    }

    #[test]
    fn a_control_socket_never_becomes_an_app() {
        let mut server = server();
        let control = server.connect().unwrap();
        for (pid, token) in [(11, 1), (12, 2), (13, 3)] {
            let _ = call(
                &mut server,
                control,
                header(pid, token),
                PortKind::Service,
                &RequestMessage::encode(&GetSessionPort),
            );
        }
        assert_eq!(server.server().pid_of(control), None);
        assert!(!server.server().is_registered(control));
        assert_eq!(server.server().registered().count(), 0);
    }

    /// All the deliveries a Mach request leads to, in order.
    fn effects(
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
    fn mach_client(server: &mut MachWindowServer<NoPixels>, pid: u32) -> ConnectionId {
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

    fn create_application(pid: u32, low: u32) -> CreateApplication {
        CreateApplication {
            psn: ProcessSerialNumber { high: 0, low },
            pid: Pid(pid),
            name: "Calculator".into(),
            constants: [Word(0x186a6), Word(0x2030), Word(3)],
            trailer: [Word(0), Word(0), Word(0x10)],
        }
    }

    #[test]
    fn a_processs_pages_are_dropped_with_its_last_connection() {
        // Before, pages were kept for the control socket for as long as it lived, whoever asked and however long ago.
        let mut server = server();
        let control = server.connect().unwrap();
        let conn = server.connect().unwrap();
        let reply = call(
            &mut server,
            conn,
            header(300, 1),
            PortKind::Session,
            &new_connection("com.apple.calculator"),
        );
        assert_eq!(retcode(&reply), 0);
        let request = RequestMessage::encode(&sugarplum_mig::shmem::GetEventShmem);
        let _ = effects(
            &mut server,
            control,
            header(300, 2),
            PortKind::Session,
            &request,
        );
        let fx = server.disconnect(conn);
        let destroyed: Vec<_> = fx
            .deliveries
            .iter()
            .filter(|d| matches!(d.message, ServerMessage::MachMemoryDestroy { .. }))
            .map(|d| d.to)
            .collect();
        assert_eq!(
            destroyed,
            [control, control],
            "both event pages, on the socket that made them"
        );
        // The same process asking again makes new ones.
        let fx = effects(
            &mut server,
            control,
            header(300, 3),
            PortKind::Session,
            &request,
        );
        assert_eq!(fx.deliveries.len(), 3);
    }

    #[test]
    fn the_event_pages_are_made_once_and_named_in_the_reply() {
        use sugarplum_mig::shmem::GetEventShmem;
        let mut server = server();
        let control = server.connect().unwrap();
        let request = RequestMessage::encode(&GetEventShmem);
        let fx = effects(
            &mut server,
            control,
            header(300, 1),
            PortKind::Session,
            &request,
        );
        let [create_a, create_b, reply] = &fx.deliveries[..] else {
            panic!("expected two creates and a reply, got {:?}", fx.deliveries);
        };
        let (a, b) = (
            PortHandle::memory(0).unwrap(),
            PortHandle::memory(1).unwrap(),
        );
        assert!(
            matches!(create_a.message, ServerMessage::MachMemoryCreate { handle, size: 0x400, access } if handle == a && access == Page::EventScoreboard.access())
        );
        assert!(
            matches!(create_b.message, ServerMessage::MachMemoryCreate { handle, size: 0x3c8, access } if handle == b && access == Page::EventSource.access())
        );
        let message = Message::parse(&reply.payload).unwrap();
        assert_eq!((message.port(0), message.port(1)), (Some(a), Some(b)));
        assert_eq!(message.header.size, 52);
        // A second process on the same socket (the relay's control socket carries many) gets pages of its own, not the first
        // process's: two creates and a reply, with the next handles.
        let fx = effects(
            &mut server,
            control,
            header(301, 2),
            PortKind::Session,
            &request,
        );
        let [_, _, reply] = &fx.deliveries[..] else {
            panic!("expected two creates and a reply, got {:?}", fx.deliveries);
        };
        let (c, d) = (
            PortHandle::memory(2).unwrap(),
            PortHandle::memory(3).unwrap(),
        );
        let message = Message::parse(&reply.payload).unwrap();
        assert_eq!((message.port(0), message.port(1)), (Some(c), Some(d)));
        // The first process asking again reuses its pages: only the reply goes out.
        let fx = effects(
            &mut server,
            control,
            header(300, 6),
            PortKind::Session,
            &request,
        );
        let [reply] = &fx.deliveries[..] else {
            panic!("expected only the reply, got {:?}", fx.deliveries);
        };
        assert_eq!(Message::parse(&reply.payload).unwrap().port(0), Some(a));
        // The display pages and the realtime page take the next handles, three and one.
        let display = effects(
            &mut server,
            control,
            header(300, 3),
            PortKind::Session,
            &RequestMessage::encode(&sugarplum_mig::shmem::GetDisplayShmem),
        );
        assert_eq!(display.deliveries.len(), 4);
        // The display state is mapped read-write by the client (which asserts that the map succeeds), the other two
        // display pages read-only.
        let accesses: Vec<MemoryAccess> = display
            .deliveries
            .iter()
            .filter_map(|d| match d.message {
                ServerMessage::MachMemoryCreate { access, .. } => Some(access),
                _ => None,
            })
            .collect();
        assert_eq!(
            accesses,
            [
                MemoryAccess::ReadWrite,
                MemoryAccess::ReadOnly,
                MemoryAccess::ReadOnly
            ]
        );
        assert_eq!(Page::DisplayState.access(), MemoryAccess::ReadWrite);
        let info = effects(
            &mut server,
            control,
            header(300, 4),
            PortKind::Session,
            &RequestMessage::encode(&sugarplum_mig::shmem::GetRealtimeDisplayInfoShmem),
        );
        let handles: Vec<_> = info
            .deliveries
            .iter()
            .filter_map(|d| match d.message {
                ServerMessage::MachMemoryCreate { handle, size, .. } => Some((handle, size)),
                _ => None,
            })
            .collect();
        assert_eq!(handles, [(PortHandle::memory(7).unwrap(), 0x1408)]);
    }

    #[test]
    fn a_registered_application_can_be_made_the_front_process() {
        let mut server = server();
        let client = mach_client(&mut server, 30);
        let other = mach_client(&mut server, 31);
        let app = create_application(30, 0x34034);
        let reply = call(
            &mut server,
            client,
            header(30, 2),
            PortKind::Connection,
            &RequestMessage::encode(&app),
        );
        assert_eq!(retcode(&reply), 0);
        assert_eq!(
            server
                .clients
                .mach(client)
                .unwrap()
                .application
                .as_ref()
                .unwrap()
                .name,
            "Calculator"
        );
        // Another process cannot register the same number, or a pid that is not its own.
        let again = create_application(31, 0x34034);
        let reply = call(
            &mut server,
            other,
            header(31, 2),
            PortKind::Connection,
            &RequestMessage::encode(&again),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        let wrong = create_application(99, 0x35035);
        let reply = call(
            &mut server,
            other,
            header(31, 3),
            PortKind::Connection,
            &RequestMessage::encode(&wrong),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));

        assert_eq!(server.server().active_pid(), None);
        let front = SetFrontProcess {
            psn: app.psn,
            options: Word(0),
            window: Word(0),
        };
        let fx = effects(
            &mut server,
            client,
            header(30, 4),
            PortKind::Connection,
            &RequestMessage::encode(&front),
        );
        // The activation is queued for the app as an event, and its event port is woken, ahead of the reply.
        assert!(matches!(
            fx.deliveries[0].message,
            ServerMessage::MachWake {
                port: PortHandle(3)
            }
        ));
        assert!(!server.mach_connection(client).unwrap().events.is_empty());
        assert_eq!(retcode(&fx.deliveries.last().unwrap().payload), 0);
        assert_eq!(server.server().active_pid(), Some(Pid(30)));
        // An unknown number is refused, and kCurrentProcess names the sender.
        let unknown = SetFrontProcess {
            psn: ProcessSerialNumber { high: 0, low: 7 },
            ..front
        };
        let reply = call(
            &mut server,
            client,
            header(30, 5),
            PortKind::Connection,
            &RequestMessage::encode(&unknown),
        );
        assert_eq!(
            (reply.len(), retcode(&reply)),
            (36, -600),
            "procNotFound, a Carbon status"
        );
        let current = SetFrontProcess {
            psn: ProcessSerialNumber::CURRENT_PROCESS,
            ..front
        };
        let _ = effects(
            &mut server,
            other,
            header(31, 6),
            PortKind::Connection,
            &RequestMessage::encode(&current),
        );
        assert_eq!(server.server().active_pid(), Some(Pid(31)));
    }

    #[test]
    fn the_notification_word_and_the_interests_are_kept_on_the_connection() {
        let mut server = server();
        let client = mach_client(&mut server, 30);
        let app = create_application(30, 0x34034);
        let _ = call(
            &mut server,
            client,
            header(30, 2),
            PortKind::Connection,
            &RequestMessage::encode(&app),
        );
        for (set, answered) in [(0xd000, 0xd010), (0x20d000, 0x20d010), (0xc000, 0x20d010)] {
            let request = SetNotifications {
                psn: app.psn,
                set: Word(set),
                clear: Word(0),
            };
            let reply = call(
                &mut server,
                client,
                header(30, 3),
                PortKind::Connection,
                &RequestMessage::encode(&request),
            );
            let message = Message::parse(&reply).unwrap();
            assert_eq!(
                u32::from_le_bytes(message.body[12..16].try_into().unwrap()),
                answered
            );
        }
        assert_eq!(
            server.clients.mach(client).unwrap().notifications,
            Word(0x20d010)
        );
        // An unknown process, and a process of another connection.
        let unknown = SetNotifications {
            psn: ProcessSerialNumber { high: 0, low: 9 },
            set: Word(1),
            clear: Word(0),
        };
        let reply = call(
            &mut server,
            client,
            header(30, 4),
            PortKind::Connection,
            &RequestMessage::encode(&unknown),
        );
        assert_eq!(retcode(&reply), -600);
        let other = mach_client(&mut server, 31);
        let foreign = SetNotifications {
            psn: app.psn,
            set: Word(1),
            clear: Word(0),
        };
        let reply = call(
            &mut server,
            other,
            header(31, 5),
            PortKind::Connection,
            &RequestMessage::encode(&foreign),
        );
        assert_eq!(retcode(&reply), -50);

        let interests = SetConnectionNotifyInterests {
            kinds: vec![sugarplum_mig::session::NotifyKind(0x388)],
        };
        let reply = call(
            &mut server,
            client,
            header(30, 6),
            PortKind::Connection,
            &RequestMessage::encode(&interests),
        );
        assert_eq!(retcode(&reply), 0);
        let process = SetProcessNotifyInterests {
            option: Word(2),
            kinds: vec![sugarplum_mig::session::NotifyKind(0xc8)],
        };
        let fx = effects(
            &mut server,
            client,
            header(30, 8),
            PortKind::Connection,
            &RequestMessage::encode(&process),
        );
        // It is answered like its sibling: a bare 36-byte success, which the client waits for.
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply, got {:?}", fx.deliveries);
        };
        assert_eq!((reply.payload.len(), retcode(&reply.payload)), (36, 0));
        let mach = server.clients.mach(client).unwrap();
        assert_eq!(mach.connection_interests, interests.kinds);
        assert_eq!(mach.process_interests, (Word(2), process.kinds));
        let mask = SetGestureEventSubmask {
            mask: sugarplum_mig::session::GestureMask(0x6000_0000_0000_0100),
        };
        let _ = call(
            &mut server,
            client,
            header(30, 7),
            PortKind::Connection,
            &RequestMessage::encode(&mask),
        );
        assert_eq!(server.clients.mach(client).unwrap().gesture_mask, mask.mask);
    }

    #[test]
    fn a_process_notify_interest_is_answered_with_a_status() {
        let mut server = server();
        let client = mach_client(&mut server, 30);
        let process = SetProcessNotifyInterests {
            option: Word(0),
            kinds: Vec::new(),
        };
        let fx = effects(
            &mut server,
            client,
            header(30, 9),
            PortKind::Connection,
            &RequestMessage::encode(&process),
        );
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply");
        };
        assert_eq!(reply.payload.len(), 36);
    }

    #[test]
    fn the_dock_and_session_answers_come_from_the_servers_state() {
        use sugarplum_mig::session::{GetDockRectWithReason, GetSpaceManagementMode};
        let mut server = server();
        let client = mach_client(&mut server, 30);
        let dock = server.server().dock_bounds();
        let reply = call(
            &mut server,
            client,
            header(30, 2),
            PortKind::Connection,
            &RequestMessage::encode(&GetDockRectWithReason),
        );
        let expected = ReplyMessage::encode(&GetDockRectWithReasonReply {
            rect: dock.rect,
            reason: dock.reason,
            orientation: dock.orientation,
        });
        assert_eq!(reply, expected);
        let reply = call(
            &mut server,
            client,
            header(30, 3),
            PortKind::Connection,
            &RequestMessage::encode(&GetSpaceManagementMode),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&GetSpaceManagementModeReply { mode: 1 })
        );
    }
}
