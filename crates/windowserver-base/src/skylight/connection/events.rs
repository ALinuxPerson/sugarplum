//! The events a connection gets: which ones, how it fetches them, and what decides what they say.

use sugarplum_ipc::ServerMessage;
use sugarplum_models::{Desktop, DesktopRect, ReturnCode, WindowId};
use sugarplum_skylight_protocol::connection::{
    CoalesceEventsInMask, ConnectionSetSpinning, GetPortStreamOutofline,
    SetBackgroundEventMaskAndShape, SetEventCapture, SetKeyTranslationTable,
    SetPressureConfigurationOverride,
};
use sugarplum_skylight_protocol::replies::ArrayReply;

use crate::limits::{MAX_KEY_TABLE_BYTES, MAX_STREAM_REPLY_BYTES};
use crate::skylight::connection::helpers::stored_on_connection;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;
use crate::{BackgroundRegion, Backings};

/// There is no trackpad with pressure sensing.
impl Handler for SetPressureConfigurationOverride {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        tracing::debug!(
            bytes = self.configuration.byte_len(),
            "SetPressureConfigurationOverride: not acted on"
        );
        if self.reserved != 0 {
            return Err(Reason::ReservedWord(self.reserved).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        Ok(())
    }
}

/// The client was woken for what is queued: hand it up to a reply's worth. It is woken again at once for what stays, and not
/// otherwise, so a client that fetches with nothing queued clears its wakeup.
impl Handler for GetPortStreamOutofline {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let app = cx.app()?;
        let (stream, records) = app.events.take(MAX_STREAM_REPLY_BYTES);
        let left = !app.events.is_empty();
        app.events.wake_pending = left;
        let port = app.event_port;
        // One line per fetch, which the apple-skylight runner counts.
        tracing::debug!(
            "mach event stream pid={} cid={} records={} bytes={} left={}",
            cx.pid.0,
            cx.client.0,
            records,
            stream.len(),
            left
        );
        if left {
            tracing::debug!("mach event wake pid={} cid={}", cx.pid.0, cx.client.0);
            cx.fx.send(cx.client, ServerMessage::MachWake { port });
        }
        Ok(ArrayReply::new(stream))
    }
}

/// The keyboard layout every client's key events are translated with.
impl Handler for SetKeyTranslationTable {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        if self.table.len() > MAX_KEY_TABLE_BYTES {
            return Err(Reason::Limit("key translation table bytes").with(ReturnCode::CG_FAILURE));
        }
        if let Err(error) = cx.server.keyboard.translation().set_table(&self.table) {
            peer_warn!(
                cx.server,
                cx.client,
                "key translation table unusable",
                cid = cx.client.0,
                bytes = self.table.len(),
                %error,
                "SetKeyTranslationTable: the table cannot be read, so the session has none"
            );
        }
        // What the layout has on its keys, not what anyone types. The VM harness reads this line, also for a table that was
        // empty or unusable, so that it does not take an earlier one for the app's.
        tracing::debug!(
            pid = cx.pid.0,
            letters = %cx.server.keyboard.translation().top_row(),
            "key translation layout"
        );
        Ok(())
    }
}

/// The mask, and the shape if the request sets one. No shape is the whole screen, and an empty one is no area.
impl Handler for SetBackgroundEventMaskAndShape {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let region = self.sets_shape.then(|| {
            if self.shape.is_null() {
                return BackgroundRegion::Screen;
            }
            // The recorded shapes fit the 1280x800 display, which does not establish their unit. They are read as desktop
            // points.
            let boxes = self.shape.cast_unit::<Desktop>().boxes();
            BackgroundRegion::Rects(boxes.into_iter().map(DesktopRect::from_box).collect())
        });
        cx.server
            .set_background(cx.client, self.mask, region, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

/// Kept on the connection.
impl Handler for SetEventCapture {
    const OUTCOME: Outcome = Outcome::Stored;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        /// Apple's status while another connection has all events to itself.
        const CAPTURED: ReturnCode = ReturnCode(1014);

        cx.app()?;
        if self.wid != WindowId::NONE && cx.server.find_window(self.wid).is_none() {
            return Err(Reason::NoWindow(self.wid).with(ReturnCode::CG_ILLEGAL_ARGUMENT));
        }
        let capture = (!self.mask.is_empty()).then_some(self);
        if capture.is_some() && cx.server.connections.events_are_captured_from(cx.client) {
            return Err(Reason::EventsCaptured.with(CAPTURED));
        }
        cx.app()?.event_capture = capture;
        tracing::debug!(cid = cx.client.0, request = ?self, "event capture kept, not acted on");
        Ok(())
    }
}

stored_on_connection! {
    CoalesceEventsInMask => |app, sent| app.coalesce_mask = sent.mask;
    ConnectionSetSpinning => |app, sent| app.spinning = sent.spinning;
}
