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
use crate::skylight::refusal::Reason;

/// There is no IOKit service behind the display.
impl Handler for ServiceForDisplayNumber {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match cx.server.display_record(self.display) {
            None => Err(Reason::NoDisplay(self.display).with(ReturnCode::CG_RANGE_CHECK)),
            Some(display) if display.unit != self.unit => {
                let (display, unit) = (self.display, self.unit);
                Err(Reason::NoDisplayUnit { display, unit }.with(ReturnCode::CG_ILLEGAL_ARGUMENT))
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
        display.ok_or(Reason::NoDisplay(self.display).with(UNKNOWN_DISPLAY))?;
        Ok(WordsReply::new([0]))
    }
}

/// The display is never dimmed.
impl Handler for DisplayIsThermallyLimited {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let display = cx.server.display_record(self.display);
        display.ok_or(Reason::NoDisplay(self.display).with(UNKNOWN_DISPLAY))?;
        Ok(false)
    }
}

impl Handler for CopyDisplayInfoDictionary {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let display = cx.server.display_record(self.display);
        let display = display.ok_or(Reason::NoDisplay(self.display).with(UNKNOWN_DISPLAY))?;
        let mode = display.mode();
        let mode = mode.ok_or(Reason::NoDisplayMode(display.id).with(UNKNOWN_DISPLAY))?;
        Ok(ArrayReply::new(display_info_dictionary(
            display.id,
            display.uuid,
            mode.pixel_size,
            display.vendor,
            display.model,
        )))
    }
}
