//! Apple's session-level routines: which notifications a connection wants, the application a client registers, the front
//! process, and the state of the displays.
//!
//! What the server tells of the display, and the seeds of its configuration, are in `display_state`.

mod display_state;
mod helpers;

use sugarplum_models::{
    AppearanceTheme, FrontOptions, PortHandle, ProcessSerialNumber, ReturnCode,
};
use sugarplum_skylight_protocol::connection::event_stream::NotificationRecord;
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::session::{
    CreateApplication, EventAppUnresponsiveStatus, EventAppUnresponsiveStatusReply,
    GetAppearanceTheme, GetAppearanceThemeReply, GetDebugOptions, GetDebugOptionsReply, GetDevices,
    GetDisplaySystemState, GetDockRectWithReason, GetDockRectWithReasonReply,
    GetMenuBarAutohideEnabled, GetSpaceManagementMode, GetSpaceManagementModeReply,
    GetSystemUIHasRTLDirection, GetWindowServerTimebase, GetWindowServerTimebaseReply,
    InitialEnableOfDisplayUpdates, NotifyKind, PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, PostBroadcastNotification,
    ProcessNotificationMask, RECORDED_DEVICES, ServerMightHaveAcceleration, SessionDeathWatchPort,
    SessionDeathWatchPortReply, SetConnectionNotifyInterests, SetDockRectWithReason,
    SetFrontProcess, SetGestureEventSubmask, SetNotifications, SetNotificationsReply,
    SetProcessNotifyInterests, SetUniversalOwner, Word,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::session::helpers::{PARAM_ERR, PROC_NOT_FOUND};
use crate::{Application, Backings, DockPlace};

pub(crate) use display_state::system_state;

/// Kept on the connection. They count for every connection of the process.
impl Handler for SetProcessNotifyInterests {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(app) = cx.server.connections.app_mut(cx.client) {
            app.process_interests = (self.option, self.kinds);
        }
        let clients: Vec<_> = cx
            .server
            .connections
            .apps()
            .map(|(id, pid, _)| (id, pid))
            .collect();
        for (sibling, _) in clients.into_iter().filter(|&(_, of)| of == cx.pid) {
            cx.server.wake_for_waiting(sibling, cx.pid, cx.fx);
        }
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetConnectionNotifyInterests {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(app) = cx.server.connections.app_mut(cx.client) {
            app.connection_interests = self.kinds;
        }
        cx.server.wake_for_waiting(cx.client, cx.pid, cx.fx);
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetGestureEventSubmask {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if let Some(app) = cx.server.connections.app_mut(cx.client) {
            app.gesture_mask = self.mask;
        }
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for PackagesEnableConnectionWindowModificationNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.server.connections.app_mut(cx.client);
        app.ok_or(MigError::BadArguments)?.window_modification = self.enable != Word(0);
        // True until a window of the connection has been modified, which nothing records yet.
        Ok(true)
    }
}

/// Kept on the connection.
impl Handler for PackagesEnableConnectionOcclusionNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.server.connections.app_mut(cx.client);
        app.ok_or(MigError::BadArguments)?.occlusion = self.enable != Word(0);
        // False until a window of the connection has been occluded, which nothing records yet.
        Ok(false)
    }
}

/// Change the notification word of the sender's own application.
impl Handler for SetNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let refused = |status| SetNotificationsReply {
            status,
            word: ProcessNotificationMask::empty(),
        };
        let Some((owner, _)) = cx.server.connections.application(self.psn) else {
            return Ok(refused(PROC_NOT_FOUND));
        };
        if owner != cx.client {
            return Ok(refused(PARAM_ERR));
        }
        let app = cx.server.connections.app_mut(cx.client);
        let app = app.ok_or(MigError::BadArguments)?;
        app.notifications = self.apply(app.notifications);
        Ok(SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: app.notifications,
        })
    }
}

/// Record the application a client registers. The stub refuses a pid that is not the connection's.
impl Handler for CreateApplication {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        // The psn is chosen by the client (LaunchServices hands them out): in the four recordings it is `0:N*0x1001` with N
        // counting up by one for each application that registers, unrelated to pid or connection, so the server cannot derive
        // it. It checks only that the psn is none of the reserved values and not another connection's.
        let reserved =
            self.psn.high == 0 && self.psn.low <= ProcessSerialNumber::CURRENT_PROCESS.low;
        if self.pid != cx.pid
            || reserved
            || cx
                .server
                .connections
                .application(self.psn)
                .is_some_and(|(owner, _)| owner != cx.client)
        {
            peer_warn!(cx.server, cx.client, "CreateApplication refused", pid = cx.pid.0, app_pid = self.pid.0, psn = %self.psn, "CreateApplication refused");
            return Err(MigError::BadArguments.into());
        }
        let app = cx.server.connections.app_mut(cx.client);
        let app = app.ok_or(MigError::BadArguments)?;
        tracing::info!(pid = cx.pid.0, psn = %self.psn, name = %self.name, "Mach application");
        app.application = Some(Application {
            psn: self.psn,
            name: self.name,
        });
        Ok(())
    }
}

/// Make a registered process the front process. `kCurrentProcess` names the sender.
impl Handler for SetFrontProcess {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let target = if self.psn == ProcessSerialNumber::CURRENT_PROCESS {
            cx.pid
        } else {
            let Some((_, target)) = cx.server.connections.application(self.psn) else {
                peer_warn!(cx.server, cx.client, "SetFrontProcess for an unknown process", cid = cx.client.0, psn = %self.psn, "SetFrontProcess for an unknown process");
                // `procNotFound` is the Carbon status for a psn nobody registered (as `SetNotifications` answers it), not a
                // MIG error.
                return Err(PROC_NOT_FOUND);
            };
            target
        };
        let options = FrontOptions::from_bits_retain(self.options.0);
        cx.server.request_activation(cx.pid, target, options, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl Handler for GetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let DockPlace {
            rect,
            reason,
            orientation,
        } = cx.server.dock_place();
        Ok(GetDockRectWithReasonReply {
            rect,
            reason,
            orientation,
        })
    }
}

/// The mode is 1 in every recording.
impl Handler for GetSpaceManagementMode {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetSpaceManagementModeReply { mode: 1 })
    }
}

/// It has none.
impl Handler for ServerMightHaveAcceleration {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

impl Handler for GetAppearanceTheme {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetAppearanceThemeReply {
            theme: AppearanceTheme::LIGHT,
        })
    }
}

impl Handler for GetSystemUIHasRTLDirection {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

impl Handler for GetWindowServerTimebase {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetWindowServerTimebaseReply {
            numerator: 1,
            denominator: 1,
        })
    }
}

/// None is set.
impl Handler for GetDebugOptions {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(GetDebugOptionsReply { options: Word(0) })
    }
}

/// Provisional: the relay's session port dies with the relay, which ends the session here.
impl Handler for SessionDeathWatchPort {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(SessionDeathWatchPortReply {
            port: PortHandle::SESSION,
        })
    }
}

/// Provisional: the Big Sur reference VM's device list, replayed as recorded.
impl Handler for GetDevices {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(ArrayReply::new(RECORDED_DEVICES))
    }
}

/// The client sends the seed of the state it has cached. Equal to ours: nothing changed, an empty array. Otherwise the
/// state of the session's display.
impl Handler for GetDisplaySystemState {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        let full = self.seed != seeds.state;
        tracing::debug!(
            "display system state pid={} cached_seed={} seed={} answer={}",
            cx.pid.0,
            self.seed,
            seeds.state,
            if full { "full" } else { "unchanged" }
        );
        Ok(ArrayReply::new(if full {
            system_state(config, seeds).encode()
        } else {
            Vec::new()
        }))
    }
}

/// Apple's server also wants an entitlement, which this one cannot see. Being the universal owner lets a connection
/// broadcast; on Big Sur it lets it change every window too.
impl Handler for SetUniversalOwner {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.claim_universal_owner(cx.client) {
            peer_warn!(
                cx.server,
                cx.client,
                "second universal owner",
                cid = cx.client.0,
                "SetUniversalOwner refused: another connection is the universal owner"
            );
            return Err(ReturnCode::CG_FAILURE);
        }
        Ok(())
    }
}

/// The bar never hides.
impl Handler for GetMenuBarAutohideEnabled {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(false)
    }
}

/// Every app that is connected takes its events, as far as this server knows. Status 1001 for a process that has
/// registered no application.
impl Handler for EventAppUnresponsiveStatus {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.connections.application(self.psn).is_none() {
            return Err(ReturnCode::CG_ILLEGAL_ARGUMENT);
        }
        Ok(EventAppUnresponsiveStatusReply::default())
    }
}

/// This server shows windows from the start.
impl Handler for InitialEnableOfDisplayUpdates {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(())
    }
}

/// Kept until the connection closes. As on Big Sur, any client may say where the Dock is.
impl Handler for SetDockRectWithReason {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self {
            rect,
            reason,
            orientation,
        } = self;
        tracing::info!(
            cid = cx.client.0,
            ?rect,
            ?reason,
            ?orientation,
            "Dock place"
        );
        let place = DockPlace {
            rect,
            reason,
            orientation,
        };
        cx.server.set_dock_place(cx.client, place);
        Ok(())
    }
}

/// A notification for every connection, the sender's too. Only the universal owner may post one, of the kinds that are for
/// clients.
impl Handler for PostBroadcastNotification {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self { kind, payload } = self;
        if !(cx.server.is_universal_owner(cx.client) && NotifyKind::BROADCASTS.contains(&kind)) {
            peer_warn!(
                cx.server,
                cx.client,
                "broadcast refused",
                cid = cx.client.0,
                kind = kind.0,
                "PostBroadcastNotification refused: not the universal owner, or a kind that is not for clients"
            );
            return Err(ReturnCode::CG_FAILURE);
        }
        let sequence = cx.server.session.next_notification();
        tracing::debug!(
            cid = cx.client.0,
            kind = kind.0,
            bytes = payload.len(),
            "broadcast"
        );
        let notification = NotificationRecord {
            kind,
            sequence,
            payload,
        };
        cx.server
            .queue_notification(&notification, &mut cx.fx.deliveries);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::{DesktopSize, DisplayChangedSeed, DisplayScale, Pid, PortKind};
    use sugarplum_skylight_protocol::connection::DisplayChangedSeedCheckValidity;
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
    use sugarplum_skylight_protocol::session::display_state::{
        DisplayStateSeed, DisplaySystemState,
    };

    use super::*;
    use crate::skylight::request::tests::{
        NoPixels, call, code, effects, new_client, reply_payload, retcode, sender, server,
    };
    use crate::{Config, WindowServer};

    #[test]
    fn a_changed_display_configuration_gets_new_seeds_and_the_old_ones_are_refused() {
        let ask_state = |server: &mut WindowServer<NoPixels>, client, cached| {
            let ask = GetDisplaySystemState {
                seed: DisplayStateSeed(cached),
            };
            let reply = call(
                server,
                client,
                sender(30, 2),
                PortKind::Session,
                &RequestMessage::encode(&ask),
            );
            let message = Message::parse(&reply).unwrap();
            match message.region(0).unwrap() {
                [] => None,
                state => Some(DisplaySystemState::decode(state).unwrap()),
            }
        };
        let is_current = |server: &mut WindowServer<NoPixels>, client, seed| {
            let ask = DisplayChangedSeedCheckValidity {
                seed: DisplayChangedSeed(seed),
            };
            let reply = call(
                server,
                client,
                sender(30, 3),
                PortKind::Connection,
                &RequestMessage::encode(&ask),
            );
            reply[36] != 0
        };
        let mut server = server();
        // Nothing the server offers changes the configuration of a session yet.
        let config = Config {
            desktop: DesktopSize::new(1440, 900),
            scale: DisplayScale::new(2),
            hotkeys: false,
        };
        let first = server.display();
        server.config = config;
        let client = new_client(&mut server, 30);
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
        let client = new_client(&mut server, 30);
        let other = new_client(&mut server, 31);
        let app = create_application(30, 0x34034);
        let reply = call(
            &mut server,
            client,
            sender(30, 2),
            PortKind::Connection,
            &RequestMessage::encode(&app),
        );
        assert_eq!(retcode(&reply), 0);
        assert_eq!(
            server
                .connections
                .app(client)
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
            sender(31, 2),
            PortKind::Connection,
            &RequestMessage::encode(&again),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));
        let wrong = create_application(99, 0x35035);
        let reply = call(
            &mut server,
            other,
            sender(31, 3),
            PortKind::Connection,
            &RequestMessage::encode(&wrong),
        );
        assert_eq!(retcode(&reply), code(MigError::BadArguments));

        assert_eq!(server.active_pid(), None);
        let front = SetFrontProcess {
            psn: app.psn,
            options: Word(0),
            window: Word(0),
        };
        let fx = effects(
            &mut server,
            client,
            sender(30, 4),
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
        assert!(!server.app_connection(client).unwrap().events.is_empty());
        assert_eq!(retcode(reply_payload(fx.deliveries.last().unwrap())), 0);
        assert_eq!(server.active_pid(), Some(Pid(30)));
        // An unknown number is refused, and kCurrentProcess names the sender.
        let unknown = SetFrontProcess {
            psn: ProcessSerialNumber { high: 0, low: 7 },
            ..front
        };
        let reply = call(
            &mut server,
            client,
            sender(30, 5),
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
            sender(31, 6),
            PortKind::Connection,
            &RequestMessage::encode(&current),
        );
        assert_eq!(server.active_pid(), Some(Pid(31)));
    }

    #[test]
    fn the_notification_word_and_the_interests_are_kept_on_the_connection() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let app = create_application(30, 0x34034);
        let _ = call(
            &mut server,
            client,
            sender(30, 2),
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
                sender(30, 3),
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
            server.connections.app(client).unwrap().notifications,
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
            sender(30, 4),
            PortKind::Connection,
            &RequestMessage::encode(&unknown),
        );
        assert_eq!(retcode(&reply), -600);
        let other = new_client(&mut server, 31);
        let foreign = SetNotifications {
            psn: app.psn,
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
        };
        let reply = call(
            &mut server,
            other,
            sender(31, 5),
            PortKind::Connection,
            &RequestMessage::encode(&foreign),
        );
        assert_eq!(retcode(&reply), -50);

        let interests = SetConnectionNotifyInterests {
            kinds: vec![sugarplum_skylight_protocol::session::NotifyKind(0x388)],
        };
        let reply = call(
            &mut server,
            client,
            sender(30, 6),
            PortKind::Connection,
            &RequestMessage::encode(&interests),
        );
        assert_eq!(retcode(&reply), 0);
        let process = SetProcessNotifyInterests {
            option: Word(2),
            kinds: vec![sugarplum_skylight_protocol::session::NotifyKind(0xc8)],
        };
        let fx = effects(
            &mut server,
            client,
            sender(30, 8),
            PortKind::Connection,
            &RequestMessage::encode(&process),
        );
        // It is answered like its sibling: a bare 36-byte success, which the client waits for.
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply, got {:?}", fx.deliveries);
        };
        let reply = reply_payload(reply);
        assert_eq!((reply.len(), retcode(reply)), (36, 0));
        let app = server.connections.app(client).unwrap();
        assert_eq!(app.connection_interests, interests.kinds);
        assert_eq!(app.process_interests, (Word(2), process.kinds));
        let mask = SetGestureEventSubmask {
            mask: sugarplum_skylight_protocol::session::GestureMask(0x6000_0000_0000_0100),
        };
        let _ = call(
            &mut server,
            client,
            sender(30, 7),
            PortKind::Connection,
            &RequestMessage::encode(&mask),
        );
        assert_eq!(
            server.connections.app(client).unwrap().gesture_mask,
            mask.mask
        );
    }

    #[test]
    fn a_process_notify_interest_is_answered_with_a_status() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let process = SetProcessNotifyInterests {
            option: Word(0),
            kinds: Vec::new(),
        };
        let fx = effects(
            &mut server,
            client,
            sender(30, 9),
            PortKind::Connection,
            &RequestMessage::encode(&process),
        );
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply");
        };
        assert_eq!(reply_payload(reply).len(), 36);
    }

    #[test]
    fn the_dock_and_session_answers_come_from_the_servers_state() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let dock = server.dock_place();
        let reply = call(
            &mut server,
            client,
            sender(30, 2),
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
            sender(30, 3),
            PortKind::Connection,
            &RequestMessage::encode(&GetSpaceManagementMode),
        );
        assert_eq!(
            reply,
            ReplyMessage::encode(&GetSpaceManagementModeReply { mode: 1 })
        );
    }
}
