//! The session-wide Spaces model for the single managed display, and the windows that have a role on it.

use std::collections::{BTreeMap, BTreeSet};

use sugarplum_models::{
    ConnectionId, DisplayId, DisplayUuid, Pid, SpaceId, SpaceMask, SpaceType, WindowId, WindowRole,
};

const FIRST_CREATED_ID: SpaceId = SpaceId(2);

/// A Space that the managed display can switch to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SpaceRecord {
    /// Its number.
    pub id: SpaceId,
    /// Its type.
    pub kind: SpaceType,
}

/// What the managed display shows and can show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ManagedDisplay {
    /// The Space it shows.
    pub current: SpaceRecord,
    /// The user and fullscreen Spaces, which it can switch to.
    pub spaces: Vec<SpaceRecord>,
}

#[derive(Clone, Debug)]
struct Space {
    kind: SpaceType,
    /// Empty if it was given none.
    name: String,
    shown: bool,
    windows: BTreeSet<WindowId>,
    /// The connection that the Space goes with, and its process. None for the user Space.
    maker: Option<(ConnectionId, Pid)>,
}

impl Space {
    const fn is_selected(&self, mask: SpaceMask) -> bool {
        if self.maker.is_some() {
            mask.selects_connection_spaces()
        } else {
            mask.selects_other_spaces()
        }
    }
}

/// Every Space. The display always shows [`SpaceId::USER`].
pub(crate) struct Spaces {
    display: DisplayUuid,
    next_id: SpaceId,
    spaces: BTreeMap<SpaceId, Space>,
    /// The display's window of [`WindowRole::Desktop`], the only role there is.
    desktop_window: Option<WindowId>,
    /// `SetNotificationConnectionForWorkspaces`: the connection that wants to hear of changes to Spaces, until it closes.
    /// What it is to be sent is not known, so it is sent nothing.
    spaces_listener: Option<ConnectionId>,
    /// `SetPreferencesForWorkspaces`: whether activating an app is to switch to a Space with its windows, if a client said.
    /// Nothing switches Spaces yet. It is the user's preference, so it stays when the connection that sent it closes.
    switch_space_on_activation: Option<bool>,
}

impl Spaces {
    pub fn new(display: DisplayUuid) -> Self {
        let user = Space {
            kind: SpaceType::User,
            name: String::new(),
            shown: true,
            windows: BTreeSet::new(),
            maker: None,
        };
        Self {
            display,
            next_id: FIRST_CREATED_ID,
            spaces: BTreeMap::from([(SpaceId::USER, user)]),
            desktop_window: None,
            spaces_listener: None,
            switch_space_on_activation: None,
        }
    }

    /// Keep which connection wants to hear of changes to Spaces, in place of the one before.
    pub const fn set_spaces_listener(&mut self, client: ConnectionId) {
        self.spaces_listener = Some(client);
    }

    /// Keep whether activating an app is to switch to a Space with its windows.
    pub const fn set_switch_space_on_activation(&mut self, switch: bool) {
        self.switch_space_on_activation = Some(switch);
    }

    /// Whether a display is the managed one, which [`DisplayUuid::MAIN`] is too.
    pub fn is_display(&self, display: DisplayUuid) -> bool {
        display == DisplayUuid::MAIN || display == self.display
    }

    /// The display's window of a role.
    pub const fn role_window(&self, role: WindowRole) -> Option<WindowId> {
        match role {
            WindowRole::Desktop => self.desktop_window,
            WindowRole::Other(_) => None,
        }
    }

    /// Give a role to a window in place of the one that had it, or to none. `false` for a role that does not exist.
    pub const fn set_role_window(&mut self, role: WindowRole, window: Option<WindowId>) -> bool {
        match role {
            WindowRole::Desktop => {
                self.desktop_window = window;
                true
            }
            WindowRole::Other(_) => false,
        }
    }

    /// Whether the Space exists.
    pub fn contains(&self, space: SpaceId) -> bool {
        self.spaces.contains_key(&space)
    }

    /// A Space's type.
    pub fn kind(&self, space: SpaceId) -> Option<SpaceType> {
        self.spaces.get(&space).map(|space| space.kind)
    }

    /// A Space's name.
    pub fn name(&self, space: SpaceId) -> Option<&str> {
        self.spaces.get(&space).map(|space| space.name.as_str())
    }

    /// The Space the display shows and those it can switch to.
    pub fn managed_display(&self) -> ManagedDisplay {
        let listed = |space: &Space| matches!(space.kind, SpaceType::User | SpaceType::Fullscreen);
        ManagedDisplay {
            current: SpaceRecord {
                id: SpaceId::USER,
                kind: SpaceType::User,
            },
            spaces: self
                .spaces
                .iter()
                .filter(|(_, space)| listed(space))
                .map(|(&id, space)| SpaceRecord {
                    id,
                    kind: space.kind,
                })
                .collect(),
        }
    }

    /// Create a Space that goes when the connection that `maker` names does.
    pub fn create(&mut self, maker: (ConnectionId, Pid), kind: SpaceType, name: String) -> SpaceId {
        let id = self.next_id;
        self.next_id = SpaceId(id.0 + 1);
        let space = Space {
            kind,
            name,
            shown: false,
            windows: BTreeSet::new(),
            maker: Some(maker),
        };
        self.spaces.insert(id, space);
        id
    }

    /// The process whose connection a Space belongs to, if it belongs to one.
    pub fn maker(&self, space: SpaceId) -> Option<Pid> {
        self.spaces.get(&space)?.maker.map(|(_, pid)| pid)
    }

    /// How many Spaces belong to a connection.
    pub fn made_by(&self, client: ConnectionId) -> usize {
        let of_client = |space: &&Space| space.maker.is_some_and(|(maker, _)| maker == client);
        self.spaces.values().filter(of_client).count()
    }

    /// Destroy the Spaces of a connection that closed, and forget it if it is the one that wants to hear of changes.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        self.spaces_listener.take_if(|listener| *listener == client);
        self.spaces
            .retain(|_, space| space.maker.is_none_or(|(maker, _)| maker != client));
    }

    /// Destroy a Space. The user Space stays.
    pub fn destroy(&mut self, space: SpaceId) {
        if space != SpaceId::USER {
            self.spaces.remove(&space);
        }
    }

    /// The Spaces that a mask selects. Its only bits that count here are the two that tell a connection's Spaces from the
    /// others: what else they select is up to the WindowServer, which this model replaces.
    pub fn list(&self, mask: SpaceMask) -> Vec<SpaceId> {
        let selected = |(_, space): &(&SpaceId, &Space)| space.is_selected(mask);
        let selected = self.spaces.iter().filter(selected);
        selected.map(|(id, _)| *id).collect()
    }

    /// The Spaces that hold at least one of the windows. A window that was
    /// never added to a Space is in the user Space. Only the Spaces that the mask selects count, as in [`Self::list`].
    pub fn spaces_for_windows(&self, mask: SpaceMask, windows: &[WindowId]) -> Vec<SpaceId> {
        let mut found = BTreeSet::new();
        for window in windows {
            let mut explicit = false;
            for (id, space) in &self.spaces {
                if space.windows.contains(window) {
                    found.insert(*id);
                    explicit = true;
                }
            }
            if !explicit {
                found.insert(SpaceId::USER);
            }
        }
        found.retain(|id| {
            self.spaces
                .get(id)
                .is_some_and(|space| space.is_selected(mask))
        });
        found.into_iter().collect()
    }

    /// Put every window in a Space. `false` if there is no such Space.
    pub fn add_windows(&mut self, windows: &[WindowId], space: SpaceId) -> bool {
        let Some(space) = self.spaces.get_mut(&space) else {
            return false;
        };
        space.windows.extend(windows);
        true
    }

    /// Forget membership and role when the server releases a window.
    pub fn forget_window(&mut self, window: WindowId) {
        self.desktop_window.take_if(|desktop| *desktop == window);
        for space in self.spaces.values_mut() {
            space.windows.remove(&window);
        }
    }

    /// Record that a Space is shown. `false` if there is no such Space.
    pub fn show(&mut self, space: SpaceId) -> bool {
        let Some(space) = self.spaces.get_mut(&space) else {
            return false;
        };
        space.shown = true;
        true
    }
}

impl Default for Spaces {
    fn default() -> Self {
        Self::new(DisplayUuid::of(DisplayId::MAIN))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SpaceType::{Connection, Fullscreen, System, User};

    const USER: SpaceId = SpaceId::USER;
    const MAKER: (ConnectionId, Pid) = (ConnectionId(9), Pid(90));

    fn create(model: &mut Spaces, kind: SpaceType) -> SpaceId {
        model.create(MAKER, kind, String::new())
    }

    fn is_shown(model: &Spaces, space: SpaceId) -> bool {
        model.spaces[&space].shown
    }

    #[test]
    fn starts_with_one_user_space() {
        let model = Spaces::default();
        assert_eq!(model.kind(USER), Some(User));
        assert_eq!(model.name(USER), Some(""));
        assert_eq!(model.list(SpaceMask::ALL), [USER]);
        assert!(is_shown(&model, USER));
        assert_eq!(model.maker(USER), None);
    }

    #[test]
    fn create_hands_out_ids_from_two_and_none_twice() {
        let mut model = Spaces::default();
        assert_eq!(create(&mut model, System), SpaceId(2));
        assert_eq!(create(&mut model, Fullscreen), SpaceId(3));
        assert_eq!(model.kind(SpaceId(2)), Some(System));
        model.destroy(SpaceId(3));
        assert!(!model.contains(SpaceId(3)));
        assert_eq!(create(&mut model, System), SpaceId(4));
    }

    #[test]
    fn destroy_leaves_the_user_space() {
        let mut model = Spaces::default();
        model.destroy(USER);
        model.destroy(SpaceId(7));
        assert_eq!(model.list(SpaceMask::ALL), [USER]);
    }

    #[test]
    fn a_role_is_one_windows_until_it_is_forgotten() {
        let mut model = Spaces::default();
        let (desktop, next) = (WindowId(10), WindowId(11));
        let role = WindowRole::Desktop;
        assert_eq!(model.role_window(role), None);
        for window in [desktop, next] {
            assert!(model.set_role_window(role, Some(window)));
            assert_eq!(model.role_window(role), Some(window));
        }
        // The window that lost the role takes nothing along.
        model.forget_window(desktop);
        assert_eq!(model.role_window(role), Some(next));
        model.forget_window(next);
        assert_eq!(model.role_window(role), None);
        // There is no other role to have.
        assert!(!model.set_role_window(WindowRole::Other(2), Some(desktop)));
        assert_eq!(model.role_window(WindowRole::Other(2)), None);
    }

    #[test]
    fn a_window_is_in_the_user_space_until_it_is_put_in_another() {
        let mut model = Spaces::default();
        let system = create(&mut model, System);
        let (a, b) = (WindowId(10), WindowId(11));
        let spaces =
            |model: &Spaces, windows: &[_]| model.spaces_for_windows(SpaceMask::ALL, windows);
        assert_eq!(spaces(&model, &[a, b]), [USER]);
        assert!(model.add_windows(&[a], system));
        assert_eq!(spaces(&model, &[a]), [system]);
        assert_eq!(spaces(&model, &[a, b]), [USER, system]);
        // It stays in the Spaces it is in.
        assert!(model.add_windows(&[a, b], USER));
        assert_eq!(spaces(&model, &[a]), [USER, system]);
        assert_eq!(spaces(&model, &[b]), [USER]);
        model.forget_window(a);
        assert_eq!(spaces(&model, &[a]), [USER]);
    }

    #[test]
    fn an_unknown_space_is_neither_shown_nor_given_windows() {
        let mut model = Spaces::default();
        let unknown = SpaceId(42);
        assert!(!model.add_windows(&[WindowId(10)], unknown));
        assert!(!model.show(unknown));
        assert_eq!((model.kind(unknown), model.name(unknown)), (None, None));
    }

    #[test]
    fn a_new_space_has_its_name_and_is_not_shown_at_first() {
        let mut model = Spaces::default();
        let space = model.create(MAKER, System, "Mission".into());
        assert_eq!(model.name(space), Some("Mission"));
        assert!(!is_shown(&model, space));
        assert!(model.show(space));
        assert!(is_shown(&model, space));
    }

    #[test]
    fn a_mask_only_tells_a_connections_spaces_from_the_others() {
        let mut model = Spaces::default();
        for mask in [0, 1, 2, 4, 7, 0x10007, u32::MAX].map(SpaceMask::from_bits_retain) {
            assert_eq!(model.list(mask), [USER]);
            assert_eq!(model.spaces_for_windows(mask, &[WindowId(5)]), [USER]);
        }
        let own = create(&mut model, Connection);
        assert!(model.add_windows(&[WindowId(5)], own));
        for (mask, spaces) in [(7, vec![USER]), (0xb, vec![own]), (0xf, vec![USER, own])] {
            assert_eq!(
                model.list(SpaceMask::from_bits_retain(mask)),
                spaces,
                "mask {mask:#x}"
            );
        }
        assert_eq!(
            model.spaces_for_windows(SpaceMask::from_bits_retain(7), &[WindowId(5)]),
            []
        );
        // The connection takes its Spaces along, and no others.
        let (client, pid) = MAKER;
        assert_eq!((model.maker(own), model.made_by(client)), (Some(pid), 1));
        model.forget_connection(client);
        assert_eq!(model.list(SpaceMask::ALL), [USER]);
    }

    #[test]
    fn the_listener_goes_with_its_connection_and_the_preference_stays() {
        let mut model = Spaces::default();
        let listener = ConnectionId(9);
        model.set_spaces_listener(listener);
        model.set_switch_space_on_activation(false);
        model.forget_connection(ConnectionId(8));
        assert_eq!(model.spaces_listener, Some(listener));
        model.forget_connection(listener);
        assert_eq!(model.spaces_listener, None);
        assert_eq!(model.switch_space_on_activation, Some(false));
    }

    #[test]
    fn the_managed_display_lists_user_and_fullscreen_spaces_only() {
        let mut model = Spaces::default();
        create(&mut model, System);
        let fullscreen = create(&mut model, Fullscreen);
        let record = |id, kind| SpaceRecord { id, kind };
        let display = model.managed_display();
        assert_eq!(display.current, record(USER, User));
        assert_eq!(
            display.spaces,
            [record(USER, User), record(fullscreen, Fullscreen)]
        );
    }
}
