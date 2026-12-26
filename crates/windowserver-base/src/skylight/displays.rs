//! Apple's routines about the displays: what the server tells of them, and the seeds of their configuration. The answers are of
//! the one display that `GetDisplaySystemState` describes, which is in `display_state`.

mod display_state;
mod helpers;

use sugarplum_models::ReturnCode;
use sugarplum_skylight_protocol::displays::{
    AcceleratorForDisplayNumber, AcceleratorForDisplayNumberReply, AcceleratorId,
    CopyDisplayInfoDictionary, DisplayCall, DisplayChangedSeedCheckValidity, DisplayGetPresetCount,
    DisplayGetRefreshTiming, DisplayIsThermallyLimited, DisplayReply, GetDisplaySystemState,
    ServiceForDisplayNumber, ServiceForDisplayNumberReply, display_info_dictionary,
};
use sugarplum_skylight_protocol::replies::{ArrayReply, WordsReply};

use crate::Backings;
use crate::skylight::displays::helpers::UNKNOWN_DISPLAY;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome, dispatch};
use crate::skylight::refusal::{Reason, Refusal};

pub(crate) use display_state::system_state;

pub(super) fn display_call<B: Backings>(
    call: DisplayCall,
    cx: &mut Cx<'_, B>,
) -> Result<DisplayReply, Refusal> {
    dispatch!(call, cx, DisplayCall => DisplayReply {
        // These need no connection of the sender's, so their handlers do not ask for one with [`Cx::app`]. They are served on
        // the session port, which a process also uses on a socket that has no connection yet.
        SystemState,
        Accelerator,
        DisplayService,
        // The handlers of all the others begin with [`Cx::app`].
        SeedValid,
        RefreshTiming,
        PresetCount,
        ThermallyLimited,
        DisplayInfo,
    })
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

#[cfg(test)]
mod tests {
    use sugarplum_models::{DesktopSize, DisplayChangedSeed, DisplayScale};
    use sugarplum_skylight_protocol::displays::display_state::{
        DisplayStateSeed, DisplaySystemState,
    };
    use sugarplum_skylight_protocol::message::Message;

    use super::*;
    use crate::skylight::request::tests::{NoPixels, ask, new_client, sender, server};
    use crate::{Config, WindowServer};

    #[test]
    fn a_changed_display_configuration_gets_new_seeds_and_the_old_ones_are_refused() {
        let ask_state = |server: &mut WindowServer<NoPixels>, client, cached| {
            let request = GetDisplaySystemState {
                seed: DisplayStateSeed(cached),
            };
            let reply = ask(server, client, sender(30, 2), &request);
            let message = Message::parse(&reply).unwrap();
            match message.region(0).unwrap() {
                [] => None,
                state => Some(DisplaySystemState::decode(state).unwrap()),
            }
        };
        let is_current = |server: &mut WindowServer<NoPixels>, client, seed| {
            let request = DisplayChangedSeedCheckValidity {
                seed: DisplayChangedSeed(seed),
            };
            let reply = ask(server, client, sender(30, 3), &request);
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
}
