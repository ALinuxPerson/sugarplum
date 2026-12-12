//! A minimal Spaces model: one managed display with the user Space and the
//! Spaces that clients create.
//!
//! On macOS the WindowServer keeps this state and Dock owns it. Here it is
//! per process, which is enough for Dock alone. The model has no FFI types.

use crate::display::{DISPLAY, VirtualDisplay};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};

/// "Displays have separate spaces", the Big Sur default.
pub const MANAGEMENT_MODE: u32 = 1;
/// The user Space that exists from the start and is current at first.
pub const USER_SPACE_ID: u64 = 1;
pub const TYPE_USER: i32 = 0;
pub const TYPE_SYSTEM: i32 = 2;
pub const TYPE_FULLSCREEN: i32 = 4;

const FIRST_CREATED_ID: u64 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    /// The Space does not exist, or the operation refuses it.
    UnknownSpace,
    /// The managed display identifier is not ours.
    UnknownDisplay,
    /// The Space type is not one the model knows.
    InvalidType,
}

#[derive(Clone, Debug)]
struct Space {
    kind: i32,
    uuid: String,
    name: Option<String>,
    owners: Vec<u32>,
    level: i32,
    shown: bool,
    windows: BTreeSet<u32>,
}

/// A value in a Space dictionary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Value {
    /// A CFNumber of type SInt64.
    Int64(i64),
    /// A CFNumber of type SInt32.
    Int(i32),
    Str(String),
}

/// The fields of one Space as they appear in the managed display's layout.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SpaceRecord {
    pub id: u64,
    pub kind: i32,
    pub uuid: String,
}

impl SpaceRecord {
    /// The keys match the persisted `com.apple.spaces` "Management Data".
    pub fn entries(&self) -> Vec<(&'static str, Value)> {
        let id = self.id as i64;
        vec![
            ("ManagedSpaceID", Value::Int64(id)),
            ("id64", Value::Int64(id)),
            ("type", Value::Int(self.kind)),
            ("uuid", Value::Str(self.uuid.clone())),
            ("wsid", Value::Int64(id)),
        ]
    }
}

/// The managed display, with its Spaces in order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedDisplay {
    pub identifier: String,
    pub current: SpaceRecord,
    pub spaces: Vec<SpaceRecord>,
}

pub struct Model {
    display: String,
    current: u64,
    next_id: u64,
    spaces: BTreeMap<u64, Space>,
}

impl Model {
    pub fn new(display: String) -> Self {
        let user = Space {
            kind: TYPE_USER,
            uuid: String::new(),
            name: None,
            owners: Vec::new(),
            level: 0,
            shown: true,
            windows: BTreeSet::new(),
        };
        Self {
            display,
            current: USER_SPACE_ID,
            next_id: FIRST_CREATED_ID,
            spaces: BTreeMap::from([(USER_SPACE_ID, user)]),
        }
    }

    pub fn display(&self) -> &str {
        &self.display
    }

    pub fn current(&self) -> u64 {
        self.current
    }

    pub fn contains(&self, space: u64) -> bool {
        self.spaces.contains_key(&space)
    }

    pub fn kind(&self, space: u64) -> Option<i32> {
        self.spaces.get(&space).map(|space| space.kind)
    }

    fn space(&self, space: u64) -> Result<&Space, Error> {
        self.spaces.get(&space).ok_or(Error::UnknownSpace)
    }

    fn space_mut(&mut self, space: u64) -> Result<&mut Space, Error> {
        self.spaces.get_mut(&space).ok_or(Error::UnknownSpace)
    }

    fn record(&self, id: u64) -> Option<SpaceRecord> {
        self.spaces.get(&id).map(|space| SpaceRecord {
            id,
            kind: space.kind,
            uuid: space.uuid.clone(),
        })
    }

    /// The layout `SLSCopyManagedDisplaySpaces` reports. Only user and
    /// fullscreen Spaces are listed.
    pub fn managed_display(&self) -> ManagedDisplay {
        let listed = |space: &Space| space.kind == TYPE_USER || space.kind == TYPE_FULLSCREEN;
        ManagedDisplay {
            identifier: self.display.clone(),
            current: self.record(self.current).expect("the current Space exists"),
            spaces: self
                .spaces
                .iter()
                .filter(|(_, space)| listed(space))
                .filter_map(|(id, _)| self.record(*id))
                .collect(),
        }
    }

    /// Create a Space of the given type: user, system or fullscreen.
    pub fn create(&mut self, kind: i32) -> Result<u64, Error> {
        if ![TYPE_USER, TYPE_SYSTEM, TYPE_FULLSCREEN].contains(&kind) {
            return Err(Error::InvalidType);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.spaces.insert(
            id,
            Space {
                kind,
                uuid: format_uuid(uuid_bytes(id)),
                name: None,
                owners: Vec::new(),
                level: 0,
                shown: false,
                windows: BTreeSet::new(),
            },
        );
        Ok(id)
    }

    /// Destroy a Space. The first user Space stays. Destroying the current
    /// Space makes the first user Space current again.
    pub fn destroy(&mut self, space: u64) -> Result<(), Error> {
        if space == USER_SPACE_ID || !self.contains(space) {
            return Err(Error::UnknownSpace);
        }
        self.spaces.remove(&space);
        if self.current == space {
            self.current = USER_SPACE_ID;
        }
        Ok(())
    }

    /// Make a user or fullscreen Space of the managed display current.
    pub fn set_current(&mut self, display: &str, space: u64) -> Result<(), Error> {
        if display != self.display {
            return Err(Error::UnknownDisplay);
        }
        match self.space(space)?.kind {
            TYPE_USER | TYPE_FULLSCREEN => {
                self.current = space;
                Ok(())
            }
            _ => Err(Error::UnknownSpace),
        }
    }

    /// The managed display a Space belongs to.
    pub fn display_for_space(&self, space: u64) -> Option<&str> {
        self.contains(space).then_some(self.display.as_str())
    }

    /// The Spaces that a mask selects. Every mask selects all Spaces: the bits
    /// are interpreted by the WindowServer, which this model replaces.
    pub fn list(&self, _mask: u32) -> Vec<u64> {
        self.spaces.keys().copied().collect()
    }

    /// The Spaces that hold at least one of the windows. A window that was
    /// never added to a Space is in the current user Space, or in the current
    /// Space if that is a fullscreen Space.
    pub fn spaces_for_windows(&self, _mask: u32, windows: &[u32]) -> Vec<u64> {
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
        found.into_iter().collect()
    }

    /// Put every window in every Space. Nothing changes if a Space is unknown.
    pub fn add_windows(&mut self, windows: &[u32], spaces: &[u64]) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            self.space_mut(*id)?.windows.extend(windows);
        }
        Ok(())
    }

    /// Take every window out of every Space. Nothing changes if a Space is
    /// unknown.
    pub fn remove_windows(&mut self, windows: &[u32], spaces: &[u64]) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            let space = self.space_mut(*id)?;
            for window in windows {
                space.windows.remove(window);
            }
        }
        Ok(())
    }

    fn check_all(&self, spaces: &[u64]) -> Result<(), Error> {
        spaces.iter().try_for_each(|id| self.space(*id).map(|_| ()))
    }

    pub fn set_shown(&mut self, spaces: &[u64], shown: bool) -> Result<(), Error> {
        self.check_all(spaces)?;
        for id in spaces {
            self.space_mut(*id)?.shown = shown;
        }
        Ok(())
    }

    pub fn is_shown(&self, space: u64) -> Result<bool, Error> {
        self.space(space).map(|space| space.shown)
    }

    pub fn set_level(&mut self, space: u64, level: i32) -> Result<(), Error> {
        self.space_mut(space)?.level = level;
        Ok(())
    }

    pub fn level(&self, space: u64) -> Result<i32, Error> {
        self.space(space).map(|space| space.level)
    }

    pub fn set_name(&mut self, space: u64, name: Option<String>) -> Result<(), Error> {
        self.space_mut(space)?.name = name;
        Ok(())
    }

    pub fn name(&self, space: u64) -> Result<Option<&str>, Error> {
        self.space(space).map(|space| space.name.as_deref())
    }

    pub fn owners(&self, space: u64) -> Result<&[u32], Error> {
        self.space(space).map(|space| space.owners.as_slice())
    }

    pub fn set_owners(&mut self, space: u64, owners: &[u32]) -> Result<(), Error> {
        let space = self.space_mut(space)?;
        space.owners.clear();
        for owner in owners {
            if !space.owners.contains(owner) {
                space.owners.push(*owner);
            }
        }
        Ok(())
    }

    pub fn add_owner(&mut self, space: u64, owner: u32) -> Result<(), Error> {
        let space = self.space_mut(space)?;
        if !space.owners.contains(&owner) {
            space.owners.push(owner);
        }
        Ok(())
    }

    pub fn remove_owner(&mut self, space: u64, owner: u32) -> Result<(), Error> {
        self.space_mut(space)?
            .owners
            .retain(|value| *value != owner);
        Ok(())
    }
}

/// The uppercase 8-4-4-4-12 form of a UUID.
pub fn format_uuid(bytes: [u8; 16]) -> String {
    let mut text = String::with_capacity(36);
    for (index, byte) in bytes.iter().enumerate() {
        if [4, 6, 8, 10].contains(&index) {
            text.push('-');
        }
        text.push_str(&format!("{byte:02X}"));
    }
    text
}

/// A version 4 UUID that differs between processes and between Spaces.
fn uuid_bytes(space: u64) -> [u8; 16] {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos() as u64);
    let mut state = nanos ^ (u64::from(std::process::id()) << 32) ^ space.rotate_left(17);
    let mut next = || {
        // SplitMix64.
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    };
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&next().to_le_bytes());
    bytes[8..].copy_from_slice(&next().to_le_bytes());
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    bytes
}

static MODEL: Mutex<Option<Model>> = Mutex::new(None);

/// Run an operation on the process-wide model, creating it on first use.
pub fn with<T>(operation: impl FnOnce(&mut Model) -> T) -> T {
    let mut guard: MutexGuard<'_, Option<Model>> =
        MODEL.lock().unwrap_or_else(|poison| poison.into_inner());
    let model = guard.get_or_insert_with(|| Model::new(VirtualDisplay::uuid_string(DISPLAY.id)));
    operation(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        Model::new("DISPLAY".into())
    }

    #[test]
    fn starts_with_one_current_user_space() {
        let model = model();
        assert_eq!(model.current(), USER_SPACE_ID);
        assert_eq!(model.kind(1), Some(TYPE_USER));
        assert_eq!(model.list(7), vec![1]);
        assert!(model.is_shown(1).unwrap());
        assert_eq!(model.level(1), Ok(0));
        assert_eq!(MANAGEMENT_MODE, 1);
    }

    #[test]
    fn create_hands_out_ids_from_two() {
        let mut model = model();
        assert_eq!(model.create(TYPE_SYSTEM), Ok(2));
        assert_eq!(model.create(TYPE_FULLSCREEN), Ok(3));
        assert_eq!(model.create(9), Err(Error::InvalidType));
        assert_eq!(model.kind(2), Some(TYPE_SYSTEM));
        assert!(!model.is_shown(2).unwrap());
    }

    #[test]
    fn destroy_refuses_the_user_space_and_unknown_ids() {
        let mut model = model();
        assert_eq!(model.destroy(1), Err(Error::UnknownSpace));
        assert_eq!(model.destroy(7), Err(Error::UnknownSpace));
        let id = model.create(TYPE_SYSTEM).unwrap();
        assert_eq!(model.destroy(id), Ok(()));
        assert!(!model.contains(id));
        assert_eq!(model.create(TYPE_SYSTEM), Ok(id + 1));
    }

    #[test]
    fn current_space_rules() {
        let mut model = model();
        let system = model.create(TYPE_SYSTEM).unwrap();
        let fullscreen = model.create(TYPE_FULLSCREEN).unwrap();
        assert_eq!(
            model.set_current("DISPLAY", system),
            Err(Error::UnknownSpace)
        );
        assert_eq!(model.set_current("DISPLAY", 99), Err(Error::UnknownSpace));
        assert_eq!(model.set_current("OTHER", 1), Err(Error::UnknownDisplay));
        assert_eq!(model.current(), 1);
        assert_eq!(model.set_current("DISPLAY", fullscreen), Ok(()));
        assert_eq!(model.current(), fullscreen);
        // Destroying the current Space falls back to the user Space.
        assert_eq!(model.destroy(fullscreen), Ok(()));
        assert_eq!(model.current(), 1);
    }

    #[test]
    fn unplaced_windows_follow_the_current_space() {
        let mut model = model();
        let fullscreen = model.create(TYPE_FULLSCREEN).unwrap();
        assert_eq!(model.spaces_for_windows(7, &[10, 11]), vec![1]);
        model.set_current("DISPLAY", fullscreen).unwrap();
        assert_eq!(model.spaces_for_windows(7, &[10]), vec![fullscreen]);
    }

    #[test]
    fn explicit_membership_replaces_the_default() {
        let mut model = model();
        let system = model.create(TYPE_SYSTEM).unwrap();
        assert_eq!(model.add_windows(&[10], &[system]), Ok(()));
        assert_eq!(model.spaces_for_windows(7, &[10]), vec![system]);
        assert_eq!(model.add_windows(&[10, 11], &[1, system]), Ok(()));
        assert_eq!(model.spaces_for_windows(7, &[10, 11]), vec![1, system]);
        assert_eq!(model.remove_windows(&[10], &[1, system]), Ok(()));
        assert_eq!(model.spaces_for_windows(7, &[11]), vec![1, system]);
        // Window 10 is back to the default.
        assert_eq!(model.spaces_for_windows(7, &[10]), vec![1]);
    }

    #[test]
    fn unknown_spaces_change_nothing() {
        let mut model = model();
        assert_eq!(model.add_windows(&[10], &[1, 42]), Err(Error::UnknownSpace));
        assert!(model.spaces.get(&1).unwrap().windows.is_empty());
        assert_eq!(model.set_shown(&[1, 42], false), Err(Error::UnknownSpace));
        assert!(model.is_shown(1).unwrap());
        assert_eq!(model.set_level(42, 3), Err(Error::UnknownSpace));
        assert_eq!(model.owners(42), Err(Error::UnknownSpace));
    }

    #[test]
    fn masks_do_not_filter() {
        let mut model = model();
        model.create(TYPE_SYSTEM).unwrap();
        for mask in [0, 1, 2, 4, 7, 0x10007, u32::MAX] {
            assert_eq!(model.list(mask), vec![1, 2]);
            assert_eq!(model.spaces_for_windows(mask, &[5]), vec![1]);
        }
    }

    #[test]
    fn show_hide_level_name_and_owners() {
        let mut model = model();
        let id = model.create(TYPE_SYSTEM).unwrap();
        model.set_shown(&[id], true).unwrap();
        assert!(model.is_shown(id).unwrap());
        model.set_shown(&[id, 1], false).unwrap();
        assert!(!model.is_shown(1).unwrap());
        model.set_level(id, -5).unwrap();
        assert_eq!(model.level(id), Ok(-5));
        assert_eq!(model.name(id), Ok(None));
        model.set_name(id, Some("Mission".into())).unwrap();
        assert_eq!(model.name(id), Ok(Some("Mission")));
        model.set_name(id, None).unwrap();
        assert_eq!(model.name(id), Ok(None));
        model.set_owners(id, &[3, 4, 3]).unwrap();
        assert_eq!(model.owners(id), Ok(&[3, 4][..]));
        model.add_owner(id, 4).unwrap();
        model.add_owner(id, 9).unwrap();
        model.remove_owner(id, 3).unwrap();
        assert_eq!(model.owners(id), Ok(&[4, 9][..]));
    }

    #[test]
    fn managed_display_lists_user_and_fullscreen_spaces_only() {
        let mut model = model();
        let system = model.create(TYPE_SYSTEM).unwrap();
        let fullscreen = model.create(TYPE_FULLSCREEN).unwrap();
        let layout = model.managed_display();
        assert_eq!(layout.identifier, "DISPLAY");
        assert_eq!(layout.current.id, 1);
        let ids: Vec<u64> = layout.spaces.iter().map(|space| space.id).collect();
        assert_eq!(ids, vec![1, fullscreen]);
        assert!(!ids.contains(&system));
        assert_eq!(model.display_for_space(system), Some("DISPLAY"));
        assert_eq!(model.display_for_space(99), None);
    }

    #[test]
    fn space_records_use_the_persisted_keys() {
        let mut model = model();
        let fullscreen = model.create(TYPE_FULLSCREEN).unwrap();
        let layout = model.managed_display();
        assert_eq!(
            layout.spaces[0].entries(),
            vec![
                ("ManagedSpaceID", Value::Int64(1)),
                ("id64", Value::Int64(1)),
                ("type", Value::Int(0)),
                ("uuid", Value::Str(String::new())),
                ("wsid", Value::Int64(1)),
            ]
        );
        let entries = layout.spaces[1].entries();
        assert_eq!(
            entries[0],
            ("ManagedSpaceID", Value::Int64(fullscreen as i64))
        );
        assert_eq!(entries[2], ("type", Value::Int(TYPE_FULLSCREEN)));
        let Value::Str(uuid) = &entries[3].1 else {
            panic!("uuid is a string")
        };
        assert_eq!(uuid.len(), 36);
        assert_eq!(uuid, &uuid.to_uppercase());
        assert_eq!(&uuid[14..15], "4");
        // The UUID stays the same for the life of the Space.
        assert_eq!(&model.managed_display().spaces[1].uuid, uuid);
    }

    #[test]
    fn created_spaces_get_distinct_uuids() {
        let mut model = model();
        let a = model.create(TYPE_FULLSCREEN).unwrap();
        let b = model.create(TYPE_FULLSCREEN).unwrap();
        let layout = model.managed_display();
        assert_ne!(layout.spaces[1].uuid, layout.spaces[2].uuid);
        assert_eq!((a, b), (2, 3));
    }

    #[test]
    fn process_model_uses_the_display_uuid() {
        let identifier = with(|model| model.display().to_owned());
        assert_eq!(identifier, "A4DA117B-2067-4430-8001-000000000001");
    }

    #[test]
    fn uuid_format() {
        assert_eq!(
            format_uuid([
                0xa4, 0xda, 0x11, 0x7b, 0x20, 0x67, 0x44, 0x30, 0x80, 0x01, 0, 0, 0, 0, 0, 1
            ]),
            "A4DA117B-2067-4430-8001-000000000001"
        );
    }
}
