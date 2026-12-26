//! What a client can ask about one display. The answers are of the display that `GetDisplaySystemState` describes.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    CopyDisplayInfoDictionary, DisplayGetPresetCount, DisplayIsThermallyLimited,
    ServiceForDisplayNumber, ServiceForDisplayNumberReply, display_info_dictionary,
};
use sugarplum_skylight_protocol::replies::{ArrayReply, WordsReply};

use super::helpers::UNKNOWN_DISPLAY;
use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};

/// There is no IOKit service behind the display.
impl Handler for ServiceForDisplayNumber {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match cx.server.display_record(self.display) {
            None => Err(ReturnCode::CG_RANGE_CHECK.into()),
            Some(display) if display.unit != self.unit => {
                Err(ReturnCode::CG_ILLEGAL_ARGUMENT.into())
            }
            Some(_) => Ok(ServiceForDisplayNumberReply {}),
        }
    }
}

/// The display has no presets.
impl Handler for DisplayGetPresetCount {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let display = cx.server.display_record(self.display);
        display.ok_or(UNKNOWN_DISPLAY)?;
        Ok(WordsReply::new([0]))
    }
}

/// The display is never dimmed.
impl Handler for DisplayIsThermallyLimited {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let display = cx.server.display_record(self.display);
        display.ok_or(UNKNOWN_DISPLAY)?;
        Ok(false)
    }
}

impl Handler for CopyDisplayInfoDictionary {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let display = cx.server.display_record(self.display);
        let display = display.ok_or(UNKNOWN_DISPLAY)?;
        let mode = display.mode().ok_or(UNKNOWN_DISPLAY)?;
        Ok(ArrayReply::new(display_info_dictionary(
            display.id,
            display.uuid,
            mode.pixel_size,
            display.vendor,
            display.model,
        )))
    }
}
