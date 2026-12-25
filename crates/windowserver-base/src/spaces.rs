//! The session-wide Spaces model for the single managed display, and the windows that have a role on it.

use std::collections::{BTreeMap, BTreeSet};
use sugarplum_models::{
    ConnectionId, DisplayId, DisplayUuid, Pid, SpaceId, SpaceLevel, SpaceMask, SpaceOwner,
    SpaceType, SpaceUuid, WindowId, WindowRole,
};
use sugarplum_protocol::spaces::{self, Error, ManagedDisplay, Request, SpaceRecord, encode};

const FIRST_CREATED_ID: SpaceId = SpaceId(2);

#[derive(Clone, Debug)]
struct Space {
    kind: SpaceType,
    uuid: Option<SpaceUuid>,
    name: Option<String>,
    owners: Vec<SpaceOwner>,
    level: SpaceLevel,
    shown: bool,
    windows: BTreeSet<WindowId>,
    /// The connection that the Space goes with, and its process.
    maker: Option<(ConnectionId, Pid)>,
}

impl Space {
    /// A Space with nothing in it that is not shown.
    const fn new(kind: SpaceType) -> Self {
        Self {
            kind,
            uuid: None,
            name: None,
            owners: Vec::new(),
            level: SpaceLevel(0),
            shown: false,
            windows: BTreeSet::new(),
            maker: None,
        }
    }

    const fn is_selected(&self, mask: SpaceMask) -> bool {
        if self.maker.is_some() {
            mask.selects_connection_spaces()
        } else {
            mask.selects_other_spaces()
        }
    }
}

/// Every Space and which one is current.
pub(crate) struct Spaces {
    display: DisplayUuid,
    current: SpaceId,
    next_id: SpaceId,
    spaces: BTreeMap<SpaceId, Space>,
    /// The display's window of [`WindowRole::Desktop`], the only role there is.
    desktop_window: Option<WindowId>,
}

impl Spaces {
    pub fn new(display: DisplayUuid) -> Self {
        let user = Space {
            shown: true,
            ..Space::new(SpaceType::User)
        };
        Self {
            display,
            current: SpaceId::USER,
            next_id: FIRST_CREATED_ID,
            spaces: BTreeMap::from([(SpaceId::USER, user)]),
            desktop_window: None,
        }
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

    /// The current Space.
    pub const fn current(&self) -> SpaceId {
        self.current
    }

    /// Whether the Space exists.
    pub fn contains(&self, space: SpaceId) -> bool {
        self.spaces.contains_key(&space)
    }

    /// A Space's type.
    pub fn kind(&self, space: SpaceId) -> Option<SpaceType> {
        self.spaces.get(&space).map(|space| space.kind)
    }

    fn space(&self, space: SpaceId) -> Result<&Space, Error> {
        self.spaces.get(&space).ok_or(Error::UnknownSpace)
    }

    fn space_mut(&mut self, space: SpaceId) -> Result<&mut Space, Error> {
        self.spaces.get_mut(&space).ok_or(Error::UnknownSpace)
    }

    fn record(&self, id: SpaceId) -> Option<SpaceRecord> {
        self.spaces.get(&id).map(|space| SpaceRecord {
            id,
            kind: space.kind,
            uuid: space.uuid,
        })
    }

    /// The layout `SLSCopyManagedDisplaySpaces` reports. Only user and
    /// fullscreen Spaces are listed.
    pub fn managed_display(&self) -> ManagedDisplay {
        let listed = |space: &Space| matches!(space.kind, SpaceType::User | SpaceType::Fullscreen);
        ManagedDisplay {
            identifier: self.display,
            current: self.record(self.current).expect("the current Space exists"),
            spaces: self
                .spaces
                .iter()
                .filter(|(_, space)| listed(space))
                .filter_map(|(id, _)| self.record(*id))
                .collect(),
        }
    }

    /// Create a Space of the given type.
    pub fn create(&mut self, kind: SpaceType) -> SpaceId {
        self.insert(Space {
            uuid: Some(SpaceUuid::random()),
            ..Space::new(kind)
        })
    }

    /// Create a Space that goes when the connection that `maker` names does.
    pub fn create_for(
        &mut self,
        maker: (ConnectionId, Pid),
        kind: SpaceType,
        name: String,
        owners: Vec<SpaceOwner>,
    ) -> SpaceId {
        self.insert(Space {
            maker: Some(maker),
            name: Some(name),
            owners,
            ..Space::new(kind)
        })
    }

    fn insert(&mut self, space: Space) -> SpaceId {
        let id = self.next_id;
        self.next_id = SpaceId(id.0 + 1);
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

    /// Destroy the Spaces of a connection that closed.
    pub fn forget_connection(&mut self, client: ConnectionId) {
        self.spaces
            .retain(|_, space| space.maker.is_none_or(|(maker, _)| maker != client));
        if !self.contains(self.current) {
            self.current = SpaceId::USER;
        }
    }

    /// Destroy a Space. The first user Space stays. Destroying the current
    /// Space makes the first user Space current again.
    pub fn destroy(&mut self, space: SpaceId) -> Result<(), Error> {
        if space == SpaceId::USER || !self.contains(space) {
            return Err(Error::UnknownSpace);
        }
        self.spaces.remove(&space);
        if self.current == space {
            self.current = SpaceId::USER;
        }
        Ok(())
    }

    /// Make a user or fullscreen Space of the managed display current.
    pub fn set_current(&mut self, display: DisplayUuid, space: SpaceId) -> Result<(), Error> {
        if display != self.display {
            return Err(Error::UnknownDisplay);
        }
        match self.space(space)?.kind {
            SpaceType::User | SpaceType::Fullscreen => {
                self.current = space;
                Ok(())
            }
            _ => Err(Error::UnknownSpace),
        }
    }

    /// The managed display a Space belongs to.
    pub fn display_for_space(&self, space: SpaceId) -> Option<DisplayUuid> {
        self.contains(space).then_some(self.display)
    }

    /// The Spaces that a mask selects. Its only bits that count here are the two that tell a connection's Spaces from the
    /// others: what else they select is up to the WindowServer, which this model replaces.
    pub fn list(&self, mask: SpaceMask) -> Vec<SpaceId> {
        let selected = |(_, space): &(&SpaceId, &Space)| space.is_selected(mask);
        let selected = self.spaces.iter().filter(selected);
        selected.map(|(id, _)| *id).collect()
    }

    /// The Spaces that hold at least one of the windows. A window that was
    /// never added to a Space is in the current user Space, or in the current
    /// Space if that is a fullscreen Space. Only the Spaces that the mask selects count, as in [`Self::list`].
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
                found.insert(self.current);
            }
        }
        found.retain(|id| {
            self.spaces
                .get(id)
                .is_some_and(|space| space.is_selected(mask))
        });
        found.into_iter().collect()
    }

    /// Put every window in every Space. Nothing changes if a Space is unknown.
    pub fn add_windows(&mut self, windows: &[WindowId], spaces: &[SpaceId]) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            self.space_mut(*id)?.windows.extend(windows);
        }
        Ok(())
    }

    /// Take every window out of every Space. Nothing changes if a Space is
    /// unknown.
    pub fn remove_windows(
        &mut self,
        windows: &[WindowId],
        spaces: &[SpaceId],
    ) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            let space = self.space_mut(*id)?;
            for window in windows {
                space.windows.remove(window);
            }
        }
        Ok(())
    }

    /// Forget membership and role when the server releases a window.
    pub fn forget_window(&mut self, window: WindowId) {
        self.desktop_window.take_if(|desktop| *desktop == window);
        for space in self.spaces.values_mut() {
            space.windows.remove(&window);
        }
    }

    fn check_all(&self, spaces: &[SpaceId]) -> Result<(), Error> {
        spaces.iter().try_for_each(|id| self.space(*id).map(|_| ()))
    }

    /// Record which Spaces are shown.
    pub fn set_shown(&mut self, spaces: &[SpaceId], shown: bool) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            self.space_mut(*id)?.shown = shown;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn is_shown(&self, space: SpaceId) -> Result<bool, Error> {
        self.space(space).map(|space| space.shown)
    }

    /// Set a Space's level.
    pub fn set_level(&mut self, space: SpaceId, level: SpaceLevel) -> Result<(), Error> {
        self.space_mut(space)?.level = level;
        Ok(())
    }

    /// A Space's level.
    pub fn level(&self, space: SpaceId) -> Result<SpaceLevel, Error> {
        self.space(space).map(|space| space.level)
    }

    /// Name a Space.
    pub fn set_name(&mut self, space: SpaceId, name: Option<String>) -> Result<(), Error> {
        self.space_mut(space)?.name = name;
        Ok(())
    }

    /// A Space's name.
    pub fn name(&self, space: SpaceId) -> Result<Option<&str>, Error> {
        self.space(space).map(|space| space.name.as_deref())
    }

    /// A Space's owners.
    pub fn owners(&self, space: SpaceId) -> Result<&[SpaceOwner], Error> {
        self.space(space).map(|space| space.owners.as_slice())
    }

    /// Replace a Space's owners.
    pub fn set_owners(&mut self, space: SpaceId, owners: &[SpaceOwner]) -> Result<(), Error> {
        let space = self.space_mut(space)?;
        space.owners.clear();
        for owner in owners {
            if !space.owners.contains(owner) {
                space.owners.push(*owner);
            }
        }
        Ok(())
    }

    /// Add an owner once.
    pub fn add_owner(&mut self, space: SpaceId, owner: SpaceOwner) -> Result<(), Error> {
        let space = self.space_mut(space)?;
        if !space.owners.contains(&owner) {
            space.owners.push(owner);
        }
        Ok(())
    }

    /// Remove an owner.
    pub fn remove_owner(&mut self, space: SpaceId, owner: SpaceOwner) -> Result<(), Error> {
        self.space_mut(space)?
            .owners
            .retain(|value| *value != owner);
        Ok(())
    }
}

impl Default for Spaces {
    fn default() -> Self {
        Self::new(DisplayUuid::of(DisplayId::MAIN))
    }
}

/// Answer one Spaces request payload with its reply payload.
pub(crate) fn dispatch(model: &mut Spaces, payload: &[u8]) -> Result<Vec<u8>, Error> {
    match spaces::decode(payload)? {
        Request::ManagedDisplay => encode(&model.managed_display()),
        Request::Current => encode(&model.current()),
        Request::SetCurrent { display, space } => encode(&model.set_current(display, space)?),
        Request::DisplayForSpace(space) => encode(&model.display_for_space(space)),
        Request::Kind(space) => encode(&model.kind(space)),
        Request::Create(kind) => encode(&model.create(kind)),
        Request::Destroy(space) => encode(&model.destroy(space)?),
        Request::List(mask) => encode(&model.list(mask)),
        Request::ForWindows { mask, windows } => encode(&model.spaces_for_windows(mask, &windows)),
        Request::AddWindows { windows, spaces } => encode(&model.add_windows(&windows, &spaces)?),
        Request::RemoveWindows { windows, spaces } => {
            encode(&model.remove_windows(&windows, &spaces)?)
        }
        Request::SetShown { spaces, shown } => encode(&model.set_shown(&spaces, shown)?),
        Request::SetLevel { space, level } => encode(&model.set_level(space, level)?),
        Request::Level(space) => encode(&model.level(space)?),
        Request::SetName { space, name } => encode(&model.set_name(space, name)?),
        Request::Name(space) => encode(&model.name(space)?),
        Request::Owners(space) => encode(&model.owners(space)?),
        Request::SetOwners { space, owners } => encode(&model.set_owners(space, &owners)?),
        Request::AddOwner { space, owner } => encode(&model.add_owner(space, owner)?),
        Request::RemoveOwner { space, owner } => encode(&model.remove_owner(space, owner)?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use SpaceType::{Fullscreen, System, User};

    const USER: SpaceId = SpaceId::USER;

    fn id(value: u64) -> SpaceId {
        SpaceId(value)
    }

    const ALL: SpaceMask = SpaceMask::from_bits_retain(7);

    fn owners<const N: usize>(values: [u32; N]) -> [SpaceOwner; N] {
        values.map(SpaceOwner)
    }

    /// The display the test model is built for.
    fn display() -> DisplayUuid {
        DisplayUuid::of(DisplayId::MAIN)
    }

    fn model() -> Spaces {
        Spaces::new(display())
    }

    #[test]
    fn starts_with_one_current_user_space() {
        let model = model();
        assert_eq!(model.current(), USER);
        assert_eq!(model.kind(USER), Some(User));
        assert_eq!(model.list(ALL), vec![USER]);
        assert!(model.is_shown(USER).unwrap());
        assert_eq!(model.level(USER), Ok(SpaceLevel(0)));
    }

    #[test]
    fn create_hands_out_ids_from_two() {
        let mut model = model();
        assert_eq!(model.create(System), id(2));
        assert_eq!(model.create(Fullscreen), id(3));
        assert_eq!(model.kind(id(2)), Some(System));
        assert!(!model.is_shown(id(2)).unwrap());
    }

    #[test]
    fn destroy_refuses_the_user_space_and_unknown_ids() {
        let mut model = model();
        assert_eq!(model.destroy(USER), Err(Error::UnknownSpace));
        assert_eq!(model.destroy(id(7)), Err(Error::UnknownSpace));
        let space = model.create(System);
        assert_eq!(model.destroy(space), Ok(()));
        assert!(!model.contains(space));
        assert_eq!(model.create(System), id(space.0 + 1));
    }

    #[test]
    fn current_space_rules() {
        let mut model = model();
        let system = model.create(System);
        let fullscreen = model.create(Fullscreen);
        assert_eq!(
            model.set_current(display(), system),
            Err(Error::UnknownSpace)
        );
        assert_eq!(
            model.set_current(display(), id(99)),
            Err(Error::UnknownSpace)
        );
        assert_eq!(
            model.set_current(DisplayUuid::of(DisplayId(2)), USER),
            Err(Error::UnknownDisplay)
        );
        assert_eq!(model.current(), USER);
        assert_eq!(model.set_current(display(), fullscreen), Ok(()));
        assert_eq!(model.current(), fullscreen);
        // Destroying the current Space falls back to the user Space.
        assert_eq!(model.destroy(fullscreen), Ok(()));
        assert_eq!(model.current(), USER);
    }

    #[test]
    fn a_role_is_one_windows_until_it_is_forgotten() {
        let mut model = model();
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
    fn unplaced_windows_follow_the_current_space() {
        let mut model = model();
        let fullscreen = model.create(Fullscreen);
        let (a, b) = (WindowId(10), WindowId(11));
        assert_eq!(model.spaces_for_windows(ALL, &[a, b]), vec![USER]);
        model.set_current(display(), fullscreen).unwrap();
        assert_eq!(model.spaces_for_windows(ALL, &[a]), vec![fullscreen]);
    }

    #[test]
    fn explicit_membership_replaces_the_default() {
        let mut model = model();
        let system = model.create(System);
        let (a, b) = (WindowId(10), WindowId(11));
        assert_eq!(model.add_windows(&[a], &[system]), Ok(()));
        assert_eq!(model.spaces_for_windows(ALL, &[a]), vec![system]);
        assert_eq!(model.add_windows(&[a, b], &[USER, system]), Ok(()));
        assert_eq!(model.spaces_for_windows(ALL, &[a, b]), vec![USER, system]);
        assert_eq!(model.remove_windows(&[a], &[USER, system]), Ok(()));
        assert_eq!(model.spaces_for_windows(ALL, &[b]), vec![USER, system]);
        // Window 10 is back to the default.
        assert_eq!(model.spaces_for_windows(ALL, &[a]), vec![USER]);
    }

    #[test]
    fn unknown_spaces_change_nothing() {
        let mut model = model();
        let unknown = id(42);
        assert_eq!(
            model.add_windows(&[WindowId(10)], &[USER, unknown]),
            Err(Error::UnknownSpace)
        );
        assert!(model.spaces.get(&USER).unwrap().windows.is_empty());
        assert_eq!(
            model.set_shown(&[USER, unknown], false),
            Err(Error::UnknownSpace)
        );
        assert!(model.is_shown(USER).unwrap());
        assert_eq!(
            model.set_level(unknown, SpaceLevel(3)),
            Err(Error::UnknownSpace)
        );
        assert_eq!(model.owners(unknown), Err(Error::UnknownSpace));
    }

    #[test]
    fn a_mask_only_tells_a_connections_spaces_from_the_others() {
        let mut model = model();
        model.create(System);
        for mask in [0, 1, 2, 4, 7, 0x10007, u32::MAX].map(SpaceMask::from_bits_retain) {
            assert_eq!(model.list(mask), vec![USER, id(2)]);
            assert_eq!(model.spaces_for_windows(mask, &[WindowId(5)]), vec![USER]);
        }
        let (client, pid) = (ConnectionId(9), Pid(90));
        let own = model.create_for((client, pid), SpaceType::Connection, "dock".into(), vec![]);
        model.add_windows(&[WindowId(5)], &[own]).unwrap();
        for (mask, spaces) in [
            (7, vec![USER, id(2)]),
            (0xb, vec![own]),
            (0xf, vec![USER, id(2), own]),
        ] {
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
        assert_eq!((model.maker(own), model.made_by(client)), (Some(pid), 1));
        model.forget_connection(client);
        assert_eq!(model.list(SpaceMask::ALL), vec![USER, id(2)]);
    }

    #[test]
    fn show_hide_level_name_and_owners() {
        let mut model = model();
        let space = model.create(System);
        model.set_shown(&[space], true).unwrap();
        assert!(model.is_shown(space).unwrap());
        model.set_shown(&[space, USER], false).unwrap();
        assert!(!model.is_shown(USER).unwrap());
        model.set_level(space, SpaceLevel(-5)).unwrap();
        assert_eq!(model.level(space), Ok(SpaceLevel(-5)));
        assert_eq!(model.name(space), Ok(None));
        model.set_name(space, Some("Mission".into())).unwrap();
        assert_eq!(model.name(space), Ok(Some("Mission")));
        model.set_name(space, None).unwrap();
        assert_eq!(model.name(space), Ok(None));
        model.set_owners(space, &owners([3, 4, 3])).unwrap();
        assert_eq!(model.owners(space), Ok(&owners([3, 4])[..]));
        model.add_owner(space, SpaceOwner(4)).unwrap();
        model.add_owner(space, SpaceOwner(9)).unwrap();
        model.remove_owner(space, SpaceOwner(3)).unwrap();
        assert_eq!(model.owners(space), Ok(&owners([4, 9])[..]));
    }

    #[test]
    fn managed_display_lists_user_and_fullscreen_spaces_only() {
        let mut model = model();
        let system = model.create(System);
        let fullscreen = model.create(Fullscreen);
        let layout = model.managed_display();
        assert_eq!(layout.identifier, display());
        assert_eq!(layout.current.id, USER);
        let ids: Vec<SpaceId> = layout.spaces.iter().map(|space| space.id).collect();
        assert_eq!(ids, vec![USER, fullscreen]);
        assert!(!ids.contains(&system));
        assert_eq!(model.display_for_space(system), Some(display()));
        assert_eq!(model.display_for_space(id(99)), None);
    }

    #[test]
    fn created_spaces_get_distinct_stable_uuids() {
        let mut model = model();
        model.create(Fullscreen);
        model.create(Fullscreen);
        let layout = model.managed_display();
        assert_ne!(layout.spaces[1].uuid, layout.spaces[2].uuid);
        let uuid = uuid::Uuid::from(layout.spaces[1].uuid.unwrap());
        assert_eq!(uuid.get_version_num(), 4);
        assert_eq!(model.managed_display(), layout);
    }
}
