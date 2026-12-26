//! What a client can ask about one display. The answers are of the display that `GetDisplaySystemState` describes.

use sugarplum_models::{DisplayId, ReturnCode};
use sugarplum_skylight_protocol::connection::{
    CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayIsThermallyLimited,
    ServiceForDisplayNumber, ServiceForDisplayNumberReply, array_reply, bool_reply,
    display_info_dictionary,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::session::display_state::DisplayRecord;
use sugarplum_skylight_protocol::window::WordsReply;
use sugarplum_windowserver_base::Backings;

use crate::MachWindowServer;
use crate::session::system_state;

impl<B: Backings> MachWindowServer<B> {
    /// `DisplayGetPresetCount`: the display has no presets.
    pub(super) fn display_preset_count(&mut self, request: DisplayGetPresetCount) -> Vec<u8> {
        self.display(request.display)
            .map_or_else(unknown_display::<DisplayGetPresetCount>, |_| {
                ReplyMessage::encode(&WordsReply::<DisplayGetPresetCount, 1>::new([0]))
            })
    }

    /// `DisplayIsThermallyLimited`: the display is never dimmed.
    pub(super) fn display_is_thermally_limited(
        &mut self,
        request: DisplayIsThermallyLimited,
    ) -> Vec<u8> {
        self.display(request.display)
            .map_or_else(unknown_display::<DisplayIsThermallyLimited>, |_| {
                bool_reply::<DisplayIsThermallyLimited>(false)
            })
    }

    /// `CopyDisplayInfoDictionary`.
    pub(super) fn display_info(&mut self, request: CopyDisplayInfoDictionary) -> Vec<u8> {
        let info = self.display(request.display).and_then(|display| {
            let pixel_size = display.mode()?.pixel_size;
            Some(display_info_dictionary(
                display.id,
                display.uuid,
                pixel_size,
                display.vendor,
                display.model,
            ))
        });
        info.map_or_else(
            unknown_display::<CopyDisplayInfoDictionary>,
            array_reply::<CopyDisplayInfoDictionary>,
        )
    }

    /// `ServiceForDisplayNumber`: there is no IOKit service behind the display.
    pub(super) fn display_service(&mut self, request: ServiceForDisplayNumber) -> Vec<u8> {
        let refuse = |code| status_reply(ServiceForDisplayNumber::ID, code);
        match self.display(request.display) {
            None => refuse(ReturnCode::CG_RANGE_CHECK),
            Some(display) if display.unit != request.unit => {
                refuse(ReturnCode::CG_ILLEGAL_ARGUMENT)
            }
            Some(_) => ReplyMessage::encode(&ServiceForDisplayNumberReply {}),
        }
    }

    /// What `GetDisplaySystemState` says of a display, or `None` if there is no such one.
    fn display(&mut self, id: DisplayId) -> Option<DisplayRecord> {
        let config = self.server.display();
        let seeds = self.display_description.seeds(config);
        let displays = system_state(config, seeds).displays;
        displays.into_iter().find(|display| display.id == id)
    }
}

/// The answer for a display that does not exist: the status that the routines about a display's Spaces have for it. Which one
/// Apple's server has is not known.
fn unknown_display<R: RequestMessage>() -> Vec<u8> {
    status_reply(R::ID, ReturnCode::CG_ILLEGAL_ARGUMENT)
}
