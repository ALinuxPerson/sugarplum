//! Which notifications a connection wants, and those that one connection sends to all.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::event_stream::NotificationRecord;
use sugarplum_skylight_protocol::session::{
    NotifyKind, PackagesEnableConnectionOcclusionNotifications,
    PackagesEnableConnectionWindowModificationNotifications, PostBroadcastNotification,
    SetConnectionNotifyInterests, SetGestureEventSubmask, SetNotifications, SetNotificationsReply,
    SetProcessNotifyInterests, Word,
};

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::session::helpers::{PARAM_ERR, PROC_NOT_FOUND};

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
        cx.app()?.window_modification = self.enable != Word(0);
        // True until a window of the connection has been modified, which nothing records yet.
        Ok(true)
    }
}

/// Kept on the connection.
impl Handler for PackagesEnableConnectionOcclusionNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?.occlusion = self.enable != Word(0);
        // False until a window of the connection has been occluded, which nothing records yet.
        Ok(false)
    }
}

/// Change the notification word of the sender's own application.
impl Handler for SetNotifications {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Some((owner, _)) = cx.server.connections.application(self.psn) else {
            return Err(Reason::NoProcess(self.psn).with(PROC_NOT_FOUND));
        };
        if owner != cx.client {
            return Err(Reason::OtherProcess(self.psn).with(PARAM_ERR));
        }
        let app = cx.app()?;
        app.notifications = self.apply(app.notifications);
        Ok(SetNotificationsReply {
            status: ReturnCode::SUCCESS,
            word: app.notifications,
        })
    }
}

/// A notification for every connection, the sender's too. Only the universal owner may post one, of the kinds that are for
/// clients.
impl Handler for PostBroadcastNotification {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let Self { kind, payload } = self;
        if !cx.server.is_universal_owner(cx.client) {
            return Err(Reason::NotUniversalOwner(kind).with(ReturnCode::CG_FAILURE));
        }
        if !NotifyKind::BROADCASTS.contains(&kind) {
            return Err(Reason::NotABroadcast(kind).with(ReturnCode::CG_FAILURE));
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
    use sugarplum_models::ProcessSerialNumber;
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::session::ProcessNotificationMask;

    use super::*;
    use crate::skylight::request::tests::{
        ask, new_client, reply_payload, retcode, send, sender, server,
    };
    use crate::skylight::session::applications::tests::create_application;

    #[test]
    fn the_notification_word_and_the_interests_are_kept_on_the_connection() {
        let mut server = server();
        let client = new_client(&mut server, 30);
        let app = create_application(30, 0x34034);
        let _ = ask(&mut server, client, sender(30, 2), &app);
        for (set, answered) in [(0xd000, 0xd010), (0x20d000, 0x20d010), (0xc000, 0x20d010)] {
            let request = SetNotifications {
                psn: app.psn,
                set: ProcessNotificationMask::from_bits_retain(set),
                clear: ProcessNotificationMask::empty(),
            };
            let reply = ask(&mut server, client, sender(30, 3), &request);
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
        let reply = ask(&mut server, client, sender(30, 4), &unknown);
        assert_eq!(retcode(&reply), -600);
        let other = new_client(&mut server, 31);
        let foreign = SetNotifications {
            psn: app.psn,
            set: ProcessNotificationMask::from_bits_retain(1),
            clear: ProcessNotificationMask::empty(),
        };
        let reply = ask(&mut server, other, sender(31, 5), &foreign);
        assert_eq!(retcode(&reply), -50);

        let interests = SetConnectionNotifyInterests {
            kinds: vec![sugarplum_skylight_protocol::session::NotifyKind(0x388)],
        };
        let reply = ask(&mut server, client, sender(30, 6), &interests);
        assert_eq!(retcode(&reply), 0);
        let process = SetProcessNotifyInterests {
            option: Word(2),
            kinds: vec![sugarplum_skylight_protocol::session::NotifyKind(0xc8)],
        };
        let fx = send(&mut server, client, sender(30, 8), &process);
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
        let _ = ask(&mut server, client, sender(30, 7), &mask);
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
        let fx = send(&mut server, client, sender(30, 9), &process);
        let [reply] = &fx.deliveries[..] else {
            panic!("expected the reply");
        };
        assert_eq!(reply_payload(reply).len(), 36);
    }
}
