//! What a client is told of the displays.

use sugarplum_skylight_protocol::replies::ArrayReply;
use sugarplum_skylight_protocol::session::GetDisplaySystemState;

use crate::Backings;
use crate::skylight::handler::{Answer, Cx, Handler, Outcome};
use crate::skylight::session::system_state;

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

#[cfg(test)]
mod tests {
    use sugarplum_models::{DesktopSize, DisplayChangedSeed, DisplayScale};
    use sugarplum_skylight_protocol::connection::DisplayChangedSeedCheckValidity;
    use sugarplum_skylight_protocol::message::Message;
    use sugarplum_skylight_protocol::session::display_state::{
        DisplayStateSeed, DisplaySystemState,
    };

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
