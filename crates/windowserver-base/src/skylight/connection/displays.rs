//! What a client can ask about one display. The answers are of the display that `GetDisplaySystemState` describes.

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::connection::{
    AcceleratorForDisplayNumber, AcceleratorForDisplayNumberReply, AcceleratorId,
    CopyDisplayInfoDictionary, DisplayChangedSeedCheckValidity, DisplayGetPresetCount,
    DisplayGetRefreshTiming, DisplayIsThermallyLimited, ServiceForDisplayNumber,
    ServiceForDisplayNumberReply, display_info_dictionary,
};
use sugarplum_skylight_protocol::replies::{ArrayReply, WordsReply};

use crate::Backings;
use crate::skylight::connection::helpers::UNKNOWN_DISPLAY;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::refusal::Reason;

/// No display has an accelerator. Its id is the unit, as in every recorded reply.
impl Handler for AcceleratorForDisplayNumber {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(AcceleratorForDisplayNumberReply {
            id: AcceleratorId(self.unit.0),
        })
    }
}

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

impl Handler for DisplayChangedSeedCheckValidity {
    const OUTCOME: Outcome = Outcome::Answered;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        let config = cx.server.display();
        let seeds = cx.server.display_description.seeds(config);
        Ok(self.seed == seeds.changed)
    }
}

/// Recorded constant, 56 of 56.
impl Handler for DisplayGetRefreshTiming {
    const OUTCOME: Outcome = Outcome::Provisional;

    fn answer<B: Backings>(self, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.app()?;
        Ok(WordsReply::new([0, 0, 0x01fc_a055, 0]))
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
