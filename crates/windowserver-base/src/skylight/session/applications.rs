//! The application a client registers, the front process and the universal owner.

use sugarplum_models::{FrontOptions, ProcessSerialNumber, ReturnCode};
use sugarplum_skylight_protocol::message::MigError;
use sugarplum_skylight_protocol::session::{
    CreateApplication, EventAppUnresponsiveStatus, EventAppUnresponsiveStatusReply,
    GetNextToFrontProcess, GetNextToFrontProcessReply, SetFrontProcess, SetUniversalOwner,
};

use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::skylight::session::helpers::{PARAM_ERR, PROC_NOT_FOUND};
use crate::{Application, Backings};

/// Record the application a client registers. The stub refuses a pid that is not the connection's.
///
/// The psn is the client's choice: LaunchServices hands them out, and nothing in the request shows which it gave to the client
/// (in the four recordings it is `0:N*0x1001`, with N counting up by one for each application that registers). So the first
/// one to register a psn has it, as on Big Sur, which only refuses one that LaunchServices keeps for another pid. This
/// server doesn't know those.
impl Handler for CreateApplication {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let reserved =
            self.psn.high == 0 && self.psn.low <= ProcessSerialNumber::CURRENT_PROCESS.low;
        if self.pid != cx.pid {
            let (pid, psn) = (self.pid, self.psn);
            let reason = Reason::ApplicationOfOtherPid { pid, psn };
            return Err(reason.with(MigError::BadArguments));
        }
        if self.psn == ProcessSerialNumber::default() {
            return Err(Reason::ReservedProcess(self.psn).with(ReturnCode::MEM_FULL_ERR));
        }
        if reserved {
            return Err(Reason::ReservedProcess(self.psn).with(MigError::BadArguments));
        }
        if cx.server.connections.application(self.psn).is_some() {
            return Err(Reason::TakenProcess(self.psn).with(PARAM_ERR));
        }
        let pid = cx.pid;
        let app = cx.app()?;
        tracing::info!(pid = pid.0, psn = %self.psn, name = %self.name, "Mach application");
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
                // `procNotFound` is the Carbon status for a psn nobody registered (as `SetNotifications` answers it), not a
                // MIG error.
                return Err(Reason::NoFrontProcess(self.psn).with(PROC_NOT_FOUND));
            };
            target
        };
        let options = FrontOptions::from_bits_retain(self.options.0);
        cx.server.request_activation(cx.pid, target, options, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// The app that was in front last of those that are still connected and registered: one that was never in front, such as Dock or
/// SystemUIServer, is not in the list. Big Sur goes through LaunchServices' list instead and leaves out hidden apps, but this
/// server knows neither which apps are hidden nor which are UI elements (SugarplumProject/sugarplum#155,
/// SugarplumProject/sugarplum#108).
impl Handler for GetNextToFrontProcess {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let mut behind = cx.server.focus.behind_front();
        let psn = behind.find_map(|pid| cx.server.connections.psn_of(pid));
        Ok(GetNextToFrontProcessReply {
            psn: psn.unwrap_or_default(),
        })
    }
}

/// Apple's server also wants an entitlement, which this one cannot see. Being the universal owner lets a connection
/// broadcast; on Big Sur it lets it change every window too.
impl Handler for SetUniversalOwner {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if !cx.server.claim_universal_owner(cx.client) {
            return Err(Reason::UniversalOwnerTaken.with(ReturnCode::CG_FAILURE));
        }
        Ok(())
    }
}

/// Every app that is connected takes its events, as far as this server knows. Status 1001 for a process that has
/// registered no application.
impl Handler for EventAppUnresponsiveStatus {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        if cx.server.connections.application(self.psn).is_none() {
            return Err(Reason::NoProcess(self.psn).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        Ok(EventAppUnresponsiveStatusReply::default())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use sugarplum_ipc::ServerMessage;
    use sugarplum_models::{Pid, PortHandle};
    use sugarplum_skylight_protocol::session::Word;

    use super::*;
    use crate::skylight::request::tests::{
        ask, code, new_client, reply_payload, retcode, send, sender, server,
    };

    pub(crate) fn create_application(pid: u32, low: u32) -> CreateApplication {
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
        let reply = ask(&mut server, client, sender(30, 2), &app);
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
        // It cannot register the same number again, and another process neither that nor a pid that is not its own.
        let reply = ask(&mut server, client, sender(30, 3), &app);
        assert_eq!(retcode(&reply), -50, "paramErr");
        let again = create_application(31, 0x34034);
        let reply = ask(&mut server, other, sender(31, 2), &again);
        assert_eq!(retcode(&reply), -50, "paramErr");
        let wrong = create_application(99, 0x35035);
        let reply = ask(&mut server, other, sender(31, 3), &wrong);
        assert_eq!(retcode(&reply), code(MigError::BadArguments));

        assert_eq!(server.active_pid(), None);
        let front = SetFrontProcess {
            psn: app.psn,
            options: Word(0),
            window: Word(0),
        };
        let fx = send(&mut server, client, sender(30, 4), &front);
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
        let reply = ask(&mut server, client, sender(30, 5), &unknown);
        assert_eq!(
            (reply.len(), retcode(&reply)),
            (36, -600),
            "procNotFound, a Carbon status"
        );
        let current = SetFrontProcess {
            psn: ProcessSerialNumber::CURRENT_PROCESS,
            ..front
        };
        let _ = send(&mut server, other, sender(31, 6), &current);
        assert_eq!(server.active_pid(), Some(Pid(31)));
    }
}
