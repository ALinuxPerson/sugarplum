//! Telling LaunchServices which app is in front, which WindowServer cannot do from outside Darling.
//!
//! The call waits for `launchservicesd`, so it is made on a thread of its own and never holds up a Mach message. Reports come
//! on the control socket only, which keeps them in the order the compositor sent them. If several wait when the thread gets
//! to them, only the newest still says who is in front: LaunchServices is told of that one. Every report is answered.

use std::io::{self, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Instant;

use sugarplum_models::{ProcessSerialNumber, ReturnCode, Seq};
use sugarplum_protocol::mach::FrontAppOutcome;
use sugarplum_protocol::{ClientMessage, Encode, FRAME_LEN, Header};
use sugarplum_sys::launch_services;

use super::{Inner, Origin, Socket, lock};

/// How the relay tells LaunchServices that an app is in front: [`launch_services::set_front_application`], except in tests.
pub type TellFrontApp =
    Box<dyn FnMut(ProcessSerialNumber) -> Result<ReturnCode, launch_services::Error> + Send>;

/// One report from the compositor.
pub(super) struct FrontAppReport {
    psn: ProcessSerialNumber,
    token: Seq,
    /// Where the answer goes.
    socket: Arc<Socket>,
}

impl FrontAppReport {
    /// Answer the report. A socket that is gone is noticed by its reader.
    fn answer(&self, outcome: FrontAppOutcome) {
        let header = Header {
            seq: self.token,
            ..Header::default()
        };
        let frame: [u8; FRAME_LEN] = ClientMessage::MachFrontAppReported { outcome }
            .encode(header)
            .into();
        if let Err(error) = lock(&self.socket.writer).write_all(&frame) {
            tracing::warn!(%error, token = %self.token, "could not answer a front app report");
        }
    }
}

/// Start the thread that makes the calls. It ends when the returned sender is dropped.
pub(super) fn start(mut tell: TellFrontApp) -> io::Result<Sender<FrontAppReport>> {
    let (sender, reports): (_, Receiver<FrontAppReport>) = channel();
    thread::Builder::new()
        .name("sugarplum-relay-front-app".to_owned())
        .spawn(move || {
            while let Ok(mut newest) = reports.recv() {
                for newer in reports.try_iter() {
                    let older = std::mem::replace(&mut newest, newer);
                    tracing::debug!(psn = %older.psn, token = %older.token, "front app report superseded");
                    older.answer(FrontAppOutcome::Superseded);
                }
                let FrontAppReport { psn, token, .. } = newest;
                let started = Instant::now();
                let result = tell(psn);
                let took = started.elapsed();
                newest.answer(match result {
                    Ok(status) => {
                        if status == ReturnCode::SUCCESS {
                            tracing::info!(%psn, %token, ?took, "reported front app");
                        } else {
                            tracing::warn!(%psn, %token, status = status.0, ?took, "LaunchServices refused a front app report");
                        }
                        FrontAppOutcome::Told(status)
                    }
                    Err(error) => {
                        tracing::warn!(%psn, %token, %error, "LaunchServices could not be told of the front app");
                        FrontAppOutcome::Unavailable
                    }
                });
            }
        })?;
    Ok(sender)
}

impl Inner {
    /// The compositor reports the front app: leave it to the thread. On a connection's socket it is refused.
    pub(super) fn report_front_app(
        &self,
        origin: Origin,
        socket: &Arc<Socket>,
        psn: ProcessSerialNumber,
        token: Seq,
    ) {
        if origin != Origin::Control {
            self.warn_once(origin, "a front app report on a connection's socket", &psn);
            return;
        }
        let report = FrontAppReport {
            psn,
            token,
            socket: socket.clone(),
        };
        if let Err(unsent) = self.front_app.send(report) {
            tracing::error!(%psn, "the thread that reports the front app is gone");
            unsent.0.answer(FrontAppOutcome::Unavailable);
        }
    }
}
