//! The Spaces that connections make for themselves, such as Dock's.

use sugarplum_models::{ConnectionId, Pid, SpaceId, SpaceType, WindowId};

use crate::{Backings, ManagedDisplay, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The display, the Space it shows and those it can switch to, which a connection's own Spaces are not among.
    pub(crate) fn managed_display(&self) -> ManagedDisplay {
        self.spaces.managed_display()
    }

    /// Make a Space that goes when `client` disconnects and is called `name`. `None` if the client has no process.
    pub(crate) fn create_connection_space(
        &mut self,
        client: ConnectionId,
        kind: SpaceType,
        name: String,
    ) -> Option<SpaceId> {
        let pid = self.connections.pid_of(client)?;
        let space = self.spaces.create((client, pid), kind, name);
        tracing::info!(cid = client.0, pid = pid.0, space = space.0, "Space made");
        Some(space)
    }

    /// How many Spaces a connection has made that are still there.
    pub(crate) fn connection_spaces(&self, client: ConnectionId) -> usize {
        self.spaces.made_by(client)
    }

    /// Destroy a Space that a connection of process `pid` made. Any other stays. Returns whether there is such a Space.
    pub(crate) fn destroy_connection_space(&mut self, pid: Pid, space: SpaceId) -> bool {
        let known = self.spaces.contains(space);
        if self.spaces.maker(space) == Some(pid) {
            self.spaces.destroy(space);
            tracing::info!(pid = pid.0, space = space.0, "Space destroyed");
        } else if known {
            tracing::debug!(
                pid = pid.0,
                space = space.0,
                "Space of another process not destroyed"
            );
        }
        known
    }

    /// Show Spaces over the current one, passing over those that do not exist. A window is drawn whether its Space is shown
    /// or not.
    pub(crate) fn show_spaces(&mut self, spaces: &[SpaceId]) {
        for &space in spaces {
            let shown = self.spaces.show(space);
            tracing::debug!(space = space.0, shown, "Space shown");
        }
    }

    /// Put every window in every Space, passing over the windows and Spaces that do not exist.
    pub(crate) fn add_windows_to_spaces(&mut self, windows: &[WindowId], spaces: &[SpaceId]) {
        let known = |&wid: &WindowId| self.windows.find(wid).is_some();
        let windows: Vec<WindowId> = windows.iter().copied().filter(known).collect();
        for &space in spaces {
            let added = self.spaces.add_windows(&windows, space);
            tracing::debug!(space = space.0, ?windows, added, "windows added to a Space");
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{DisplayId, DisplayUuid, SpaceMask};

    use super::*;
    use crate::mach::Outgoing;
    use crate::mach::request::tests::server;

    /// A full-screen Space, which no app can ask for as its connection's own.
    #[test]
    fn a_connections_space_is_there_for_all_until_the_connection_closes() {
        let mut server = server();
        let maker = server.connect().unwrap();
        assert!(server.register(maker, Pid(10)));
        let all = SpaceMask::ALL;
        let made = server.create_connection_space(maker, SpaceType::Fullscreen, "Full".to_string());
        let space = made.expect("a Space");
        assert_eq!(server.space_type(space), Some(SpaceType::Fullscreen));
        assert_eq!(server.space_name(space), Some("Full"));
        assert_eq!(server.space_type(SpaceId::USER), Some(SpaceType::User));
        assert_eq!(server.space_type(SpaceId(99)), None);
        assert!(server.spaces(all).contains(&space));
        // It is not the one the display shows.
        for (named, current) in [
            (DisplayUuid::MAIN, Some(SpaceId::USER)),
            (DisplayUuid::of(DisplayId::MAIN), Some(SpaceId::USER)),
            (DisplayUuid::of(DisplayId(7)), None),
        ] {
            assert_eq!(server.current_space(named), current, "{named}");
        }
        server.remove_connection(maker, &mut Outgoing::default());
        assert_eq!(server.space_type(space), None);
        assert_eq!(server.spaces(all), [SpaceId::USER]);
    }
}
