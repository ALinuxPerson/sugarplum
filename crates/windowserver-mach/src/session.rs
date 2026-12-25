//! Apple's session-level routines: which notifications a connection wants, the application a client registers, the front
//! process, and the state of the displays.
//!
//! What the server tells of the display, and the seeds of its configuration, are in `display_state`.

mod display_state;
mod state;

use sugarplum_mig::connection::bool_reply;
use sugarplum_mig::connection::event_stream::NotificationRecord;
use sugarplum_mig::message::{MigError, status_reply};
use sugarplum_mig::routine::{ReplyMessage, RequestMessage};
use sugarplum_mig::session::{
    ArrayReply, CreateApplication, EventAppUnresponsiveStatus, EventAppUnresponsiveStatusReply,
    GetAppearanceThemeReply, GetDebugOptionsReply, GetDevices, GetDisplaySystemState,
    GetDockRectWithReasonReply, GetMenuBarAutohideEnabled, GetSpaceManagementModeReply,
    GetSystemUIHasRTLDirectionReply, GetWindowServerTimebaseReply, NotifyKind,
    PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionOcclusionNotificationsReply,
    PackagesEnableConnectionWindowModificationNotifications,
    PackagesEnableConnectionWindowModificationNotificationsReply, PostBroadcastNotification,
    ProcessNotificationMask, RECORDED_DEVICES, ServerMightHaveAccelerationReply,
    SessionDeathWatchPortReply, SetConnectionNotifyInterests, SetDockRectWithReason,
    SetFrontProcess, SetGestureEventSubmask, SetNotifications, SetNotificationsReply,
    SetProcessNotifyInterests, SetUniversalOwner, Word,
};
use sugarplum_models::{
    AppearanceTheme, ConnectionId, FrontOptions, Pid, PortHandle, ProcessSerialNumber, ReturnCode,
};
use sugarplum_protocol::spaces::MANAGEMENT_MODE;
use sugarplum_windowserver_base::{Backings, DockPlace, Effects};

use crate::MachWindowServer;
use crate::request::{Answer, done, reply};

pub(crate) use state::SessionState;

pub(crate) use display_state::{DisplayDescription, system_state};

const PROC_NOT_FOUND: ReturnCode = ReturnCode::PROC_NOT_FOUND;
const PARAM_ERR: ReturnCode = ReturnCode::PARAM_ERR;

impl<B: Backings> MachWindowServer<B> {
    /// `SetProcessNotifyInterests`: kept on the connection. They count for every connection of the process.
    pub(super) fn set_process_interests(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: SetProcessNotifyInterests,
        fx: &mut Effects,
    ) -> Answer {
        let SetProcessNotifyInterests { option, kinds } = request;
        if let Some(mach) = self.clients.mach_mut(client) {
            mach.process_interests = (option, kinds);
        }
        let clients: Vec<_> = self.clients.mach_clients().collect();
        for (sibling, _) in clients.into_iter().filter(|&(_, of)| of == pid) {
            self.wake_for_waiting(sibling, pid, fx);
        }
        done::<SetProcessNotifyInterests>()
    }

    /// `SetConnectionNotifyInterests`: kept on the connection.
    pub(super) fn set_connection_interests(
        &mut self,
        client: ConnectionId,
        pid: Pid,
        request: SetConnectionNotifyInterests,
        fx: &mut Effects,
    ) -> Answer {
        if let Some(mach) = self.clients.mach_mut(client) {
            mach.connection_interests = request.kinds;
        }
        self.wake_for_waiting(client, pid, fx);
        done::<SetConnectionNotifyInterests>()
    }

    /// `SetGestureEventSubmask`: kept on the connection.
    pub(super) fn set_gesture_mask(
        &mut self,
        client: ConnectionId,
        request: SetGestureEventSubmask,
    ) -> Answer {
        if let Some(mach) = self.clients.mach_mut(client) {
            mach.gesture_mask = request.mask;
        }
        done::<SetGestureEventSubmask>()
    }

    /// `PackagesEnableConnectionWindowModificationNotifications`: kept on the connection.
    pub(super) fn enable_window_modification(
        &mut self,
        client: ConnectionId,
        switch: PackagesEnableConnectionWindowModificationNotifications,
    ) -> Answer {
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        mach.window_modification = switch.enable != Word(0);
        // True until a window of the connection has been modified, which nothing records yet.
        reply(ReplyMessage::encode(
            &PackagesEnableConnectionWindowModificationNotificationsReply { value: true },
        ))
    }

    /// `PackagesEnableConnectionOcclusionNotifications`: kept on the connection.
    pub(super) fn enable_occlusion(
        &mut self,
        client: ConnectionId,
        switch: PackagesEnableConnectionOcclusionNotifications,
    ) -> Answer {
        let Some(mach) = self.clients.mach_mut(client) else {
            return Err(MigError::BadArguments);
        };
        mach.occlusion = switch.enable != Word(0);
        // False until a window of the connection has been occluded, which nothing records yet.
        reply(ReplyMessage::encode(
            &PackagesEnableConnectionOcclusionNotificationsReply { value: false },
        ))
    }

    /// `GetDockRectWithReason`.
    pub(super) fn dock_rect(&self) -> Answer {
        let DockPlace {
            rect,
            reason,
            orientation,
        } = self.server.dock_place();
        reply(ReplyMessage::encode(&GetDockRectWithReasonReply {
            rect,
            reason,
            orientation,
        }))
    }

    /// `SetDockRectWithReason`: kept until the connection closes. As on Big Sur, any client may say where the Dock is.
    pub(super) fn set_dock_rect(
        &mut self,
        client: ConnectionId,
        set: SetDockRectWithReason,
    ) -> Answer {
        let SetDockRectWithReason {
            rect,
            reason,
            orientation,
        } = set;
        tracing::info!(cid = client.0, ?rect, ?reason, ?orientation, "Dock place");
        let place = DockPlace {
            rect,
            reason,
            orientation,
        };
        self.server.set_dock_place(client, place);
        done::<SetDockRectWithReason>()
    }

    /// `SetNotifications`: change the notification word of the sender's own application.
    pub(super) fn set_notifications(
        &mut self,
        client: ConnectionId,
        set: &SetNotifications,
    ) -> Answer {
        let Some((owner, _)) = self.clients.application(set.psn) else {
            return reply(ReplyMessage::encode(&SetNotificationsReply {
                status: PROC_NOT_FOUND,
                word: ProcessNotificationMask::empty(),
            }));
        };
        if owner != client {
            return reply(ReplyMessage::encode(&SetNotificationsReply {
                status: PARAM_ERR,
                word: ProcessNotificationMask::empty(),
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
    /// empty array. Otherwise the state of the session's display.
    pub(super) fn display_state(&mut self, pid: Pid, ask: GetDisplaySystemState) -> Answer {
        let config = self.server.display();
        let seeds = self.display_description.seeds(config);
        let full = ask.seed != seeds.state;
        tracing::debug!(
            "display system state pid={} cached_seed={} seed={} answer={}",
            pid.0,
            ask.seed,
            seeds.state,
            if full { "full" } else { "unchanged" }
        );
        let state = if full {
            display_state::system_state(config, seeds).encode()
        } else {
            Vec::new()
        };
        reply(ReplyMessage::encode(
            &ArrayReply::<GetDisplaySystemState>::new(state),
        ))
    }

    /// `EventAppUnresponsiveStatus`: every app that is connected takes its events, as far as this server knows. Status 1001
    /// for a process that has registered no application over Mach, which is also what a client of the socket protocol gets.
    pub(super) fn unresponsive_status(&self, ask: EventAppUnresponsiveStatus) -> Answer {
        reply(if self.clients.application(ask.psn).is_some() {
            ReplyMessage::encode(&EventAppUnresponsiveStatusReply::default())
        } else {
            let code = ReturnCode::CG_ILLEGAL_ARGUMENT;
            status_reply(EventAppUnresponsiveStatus::ID, code)
        })
    }

    /// `PostBroadcastNotification`: a notification for every connection, the sender's too. Only the universal owner may post
    /// one, of the kinds that are for clients.
    pub(super) fn broadcast(
        &mut self,
        client: ConnectionId,
        post: PostBroadcastNotification,
        fx: &mut Effects,
    ) -> Answer {
        let PostBroadcastNotification { kind, payload } = post;
        if !(self.server.is_universal_owner(client) && NotifyKind::BROADCASTS.contains(&kind)) {
            peer_warn!(
                self,
                client,
                "broadcast refused",
                cid = client.0,
                kind = kind.0,
                "PostBroadcastNotification refused: not the universal owner, or a kind that is not for clients"
            );
            return reply(status_reply(
                PostBroadcastNotification::ID,
                ReturnCode::CG_FAILURE,
            ));
        }
        let sequence = self.session.next_notification();
        tracing::debug!(
            cid = client.0,
            kind = kind.0,
            bytes = payload.len(),
            "broadcast"
        );
        let notification = NotificationRecord {
            kind,
            sequence,
            payload,
        };
        self.queue_notification(&notification, &mut fx.deliveries);
        done::<PostBroadcastNotification>()
    }

    /// `SetUniversalOwner`. Apple's server also wants an entitlement, which this one cannot see. Being the universal owner
    /// lets a connection broadcast; on Big Sur it lets it change every window too.
    pub(super) fn set_universal_owner(&mut self, client: ConnectionId) -> Answer {
        if !self.server.claim_universal_owner(client) {
            peer_warn!(
                self,
                client,
                "second universal owner",
                cid = client.0,
                "SetUniversalOwner refused: another connection is the universal owner"
            );
            return reply(status_reply(SetUniversalOwner::ID, ReturnCode::CG_FAILURE));
        }
        done::<SetUniversalOwner>()
    }

    /// Record the application a client registers. The stub refuses a pid that is not the connection's.
    pub(super) fn create_application(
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
        mach.application = Some(crate::connection::Application {
            psn: app.psn,
            name: app.name,
        });
        done::<CreateApplication>()
    }

    /// Make a registered process the front process, through the function the socket protocol's
    /// `ActivatePid` calls. `kCurrentProcess` names the sender, as in the overlay's `_SLPSSetFrontProcessWithOptions`.
    pub(super) fn set_front_process(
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

/// `GetMenuBarAutohideEnabled`: the bar never hides.
pub(super) fn menu_bar_autohide() -> Answer {
    reply(bool_reply::<GetMenuBarAutohideEnabled>(false))
}

/// `GetSpaceManagementMode`.
pub(super) fn space_management_mode() -> Answer {
    reply(ReplyMessage::encode(&GetSpaceManagementModeReply {
        mode: u64::from(MANAGEMENT_MODE),
    }))
}

/// `ServerMightHaveAcceleration`: it has none.
pub(super) fn acceleration() -> Answer {
    reply(ReplyMessage::encode(&ServerMightHaveAccelerationReply {
        accelerated: false,
    }))
}

/// `GetAppearanceTheme`.
pub(super) fn appearance_theme() -> Answer {
    reply(ReplyMessage::encode(&GetAppearanceThemeReply {
        theme: AppearanceTheme::LIGHT,
    }))
}

/// `GetSystemUIHasRTLDirection`.
pub(super) fn rtl_direction() -> Answer {
    reply(ReplyMessage::encode(&GetSystemUIHasRTLDirectionReply {
        rtl: false,
    }))
}

/// `GetWindowServerTimebase`.
pub(super) fn timebase() -> Answer {
    reply(ReplyMessage::encode(&GetWindowServerTimebaseReply {
        numerator: 1,
        denominator: 1,
    }))
}

/// `GetDebugOptions`: none is set.
pub(super) fn debug_options() -> Answer {
    reply(ReplyMessage::encode(&GetDebugOptionsReply {
        options: Word(0),
    }))
}

/// `SessionDeathWatchPort`. Provisional: the relay's session port dies with the relay, which ends the session here.
pub(super) fn death_watch_port() -> Answer {
    reply(ReplyMessage::encode(&SessionDeathWatchPortReply {
        port: PortHandle::SESSION,
    }))
}

/// `GetDevices`. Provisional: the Big Sur reference VM's device list, replayed as recorded.
pub(super) fn devices() -> Answer {
    reply(ReplyMessage::encode(&ArrayReply::<GetDevices>::new(
        RECORDED_DEVICES,
    )))
}

#[cfg(test)]
mod tests {
    use sugarplum_mig::connection::DisplayChangedSeedCheckValidity;
    use sugarplum_mig::message::Message;
    use sugarplum_mig::session::display_state::{DisplayStateSeed, DisplaySystemState};
    use sugarplum_models::{DesktopSize, DisplayChangedSeed, DisplayScale, PortKind};
    use sugarplum_protocol::ServerMessage;
    use sugarplum_windowserver_base::{Config, WindowServer};

    use super::*;
    use crate::request::tests::{
        NoPixels, call, code, effects, header, mach_client, retcode, server,
    };

    #[test]
    fn a_changed_display_configuration_gets_new_seeds_and_the_old_ones_are_refused() {
        let ask_state = |server: &mut MachWindowServer<NoPixels>, client, cached| {
            let ask = GetDisplaySystemState {
                seed: DisplayStateSeed(cached),
            };
            let reply = call(
                server,
                client,
                header(30, 2),
                PortKind::Session,
                &RequestMessage::encode(&ask),
            );
            let message = Message::parse(&reply).unwrap();
            match message.region(0).unwrap() {
                [] => None,
                state => Some(DisplaySystemState::decode(state).unwrap()),
            }
        };
        let is_current = |server: &mut MachWindowServer<NoPixels>, client, seed| {
            let ask = DisplayChangedSeedCheckValidity {
                seed: DisplayChangedSeed(seed),
            };
            let reply = call(
                server,
                client,
                header(30, 3),
                PortKind::Connection,
                &RequestMessage::encode(&ask),
            );
            reply[36] != 0
        };
        let mut server = server();
        // Nothing changes the configuration of a session yet, so another session takes this one's place.
        let config = Config {
            desktop: DesktopSize::new(1440, 900),
            scale: DisplayScale::new(2),
            keyboard_layout: "us".to_string(),
            hotkeys: false,
        };
        let first = server.server.display();
        server.server = WindowServer::new(config, NoPixels);
        let client = mach_client(&mut server, 30);
        // Whichever request comes first after the change sees it.
        assert!(!is_current(&mut server, client, 4));
        assert!(is_current(&mut server, client, 5));
        let state = ask_state(&mut server, client, 8).expect("the cached state is out of date");
        assert_eq!(state.seeds.state, DisplayStateSeed(9));
        assert_eq!(state.seeds.changed, DisplayChangedSeed(5));
        let mode = state.displays[0].mode().unwrap();
        assert_eq!(mode.size, DesktopSize::new(1440, 900));
        assert_eq!(
            (mode.pixel_size.width, mode.pixel_size.height),
            (2880, 1800)
        );
        // Asking again changes nothing, and going back to the first configuration is a change too.
        assert_eq!(ask_state(&mut server, client, 9), None);
        assert!(is_current(&mut server, client, 5));
        let seeds = server.display_description.seeds(first);
        assert_eq!(
            (seeds.state, seeds.changed),
            (DisplayStateSeed(10), DisplayChangedSeed(6))
        );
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
                set: ProcessNotificationMask::from_bits_retain(set),
                clear: ProcessNotificationMask::empty(),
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
            ProcessNotificationMask::from_bits_retain(0x20d010)
        );
        // An unknown process, and a process of another connection.
        let unknown = SetNotifications {
            psn: ProcessSerialNumber { high: 0, low: 9 },
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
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
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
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
            rect: euclid::Rect::new(dock.rect.origin.to_f32(), dock.rect.size.to_f32()),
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
