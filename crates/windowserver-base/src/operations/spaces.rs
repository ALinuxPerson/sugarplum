//! The Spaces that connections make for themselves, such as Dock's.

use sugarplum_models::{ConnectionId, Pid, SpaceId, SpaceOwner, SpaceType, WindowId};
use sugarplum_protocol::spaces::ManagedDisplay;

use crate::{Backings, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// The display, the Space it shows and those it can switch to, which a connection's own Spaces are not among.
    pub fn managed_display(&self) -> ManagedDisplay {
        self.spaces.managed_display()
    }

    /// Make a Space that goes when `client` disconnects, is called `name` and is for the processes `owners`. `None` if the
    /// client has named no process.
    pub fn create_connection_space(
        &mut self,
        client: ConnectionId,
        kind: SpaceType,
        name: String,
        owners: &[Pid],
    ) -> Option<SpaceId> {
        let pid = self.sessions.pid_of(client)?;
        let owners = owners.iter().map(|pid| SpaceOwner(pid.0)).collect();
        let space = self.spaces.create_for((client, pid), kind, name, owners);
        tracing::info!(cid = client.0, pid = pid.0, space = space.0, "Space made");
        Some(space)
    }

    /// How many Spaces a connection has made that are still there.
    pub fn connection_spaces(&self, client: ConnectionId) -> usize {
        self.spaces.made_by(client)
    }

    /// Destroy a Space that a connection of process `pid` made. Any other stays. Returns whether there is such a Space.
    pub fn destroy_connection_space(&mut self, pid: Pid, space: SpaceId) -> bool {
        let known = self.spaces.contains(space);
        if self.spaces.maker(space) == Some(pid) {
            let destroyed = self.spaces.destroy(space).is_ok();
            tracing::info!(pid = pid.0, space = space.0, destroyed, "Space destroyed");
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
    pub fn show_spaces(&mut self, spaces: &[SpaceId]) {
        for &space in spaces {
            let shown = self.spaces.set_shown(&[space], true).is_ok();
            tracing::debug!(space = space.0, shown, "Space shown");
        }
    }

    /// Put every window in every Space, passing over the windows and Spaces that do not exist.
    pub fn add_windows_to_spaces(&mut self, windows: &[WindowId], spaces: &[SpaceId]) {
        let known = |&wid: &WindowId| self.windows.find(wid).is_some();
        let windows: Vec<WindowId> = windows.iter().copied().filter(known).collect();
        for &space in spaces {
            let added = self.spaces.add_windows(&windows, &[space]).is_ok();
            tracing::debug!(space = space.0, ?windows, added, "windows added to a Space");
        }
    }
}
