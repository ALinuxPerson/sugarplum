//! What a client can ask about one display. The answers are of the display that `GetDisplaySystemState` describes.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayIsThermallyLimited,
    ServiceForDisplayNumber, ServiceForDisplayNumberReply, array_reply, bool_reply,
    display_info_dictionary,
};
use sugarplum_skylight_protocol::message::status_reply;
use sugarplum_skylight_protocol::routine::{ReplyMessage, RequestMessage};
use sugarplum_skylight_protocol::window::WordsReply;

use super::helpers::unknown_display;
use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// `ServiceForDisplayNumber`: there is no IOKit service behind the display.
    pub(crate) fn display_service(&mut self, request: ServiceForDisplayNumber) -> Vec<u8> {
        let refuse = |code| status_reply(ServiceForDisplayNumber::ID, code);
        match self.display_record(request.display) {
            None => refuse(ReturnCode::CG_RANGE_CHECK),
            Some(display) if display.unit != request.unit => {
                refuse(ReturnCode::CG_ILLEGAL_ARGUMENT)
            }
            Some(_) => ReplyMessage::encode(&ServiceForDisplayNumberReply {}),
        }
    }

    /// `DisplayGetPresetCount`: the display has no presets.
    pub(crate) fn display_preset_count(&mut self, request: DisplayGetPresetCount) -> Vec<u8> {
        self.display_record(request.display)
            .map_or_else(unknown_display::<DisplayGetPresetCount>, |_| {
                ReplyMessage::encode(&WordsReply::<DisplayGetPresetCount, 1>::new([0]))
            })
    }

    /// `DisplayIsThermallyLimited`: the display is never dimmed.
    pub(crate) fn display_is_thermally_limited(
        &mut self,
        request: DisplayIsThermallyLimited,
    ) -> Vec<u8> {
        self.display_record(request.display)
            .map_or_else(unknown_display::<DisplayIsThermallyLimited>, |_| {
                bool_reply::<DisplayIsThermallyLimited>(false)
            })
    }

    /// `CopyDisplayInfoDictionary`.
    pub(crate) fn display_info(&mut self, request: CopyDisplayInfoDictionary) -> Vec<u8> {
        let info = self.display_record(request.display).and_then(|display| {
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
}
