//! Spaces C ABI over `sugarplum_skylight::space`. Dock owns Spaces on macOS and the
//! WindowServer keeps their state. The session model lives in sugarplum-windowserver.
//!
//! Each signature cites the Big Sur 20G1443 x86_64 dyld shared cache address.
//! Functions that send a request without reading a reply are void in SkyLight.
//! They return a CGError-style status here, which callers ignore.

use std::ptr::null_mut;
use sugarplum_models::{
    CgError, ConnectionId, DisplayId, DisplayUuid, SpaceId, SpaceLevel, SpaceMask, SpaceOwner,
    SpaceType, SpaceUuid, WindowId,
};
use sugarplum_skylight::space::{Error, MANAGEMENT_MODE, ManagedDisplay, Request, SpaceRecord};
use sugarplum_sys::{
    cf,
    darwin::{Raw, Rect},
};

use super::skylight;

macro_rules! debug {
    ($($fields:tt)*) => {
        crate::logging::with_logging(|| tracing::debug!($($fields)*))
    };
}

/// What `SLSSpaceGetType` returns when the request fails.
const UNKNOWN_SPACE_TYPE: i32 = 3;

const fn status(result: Result<(), Error>) -> i32 {
    if result.is_ok() {
        0
    } else {
        CgError::Failure.code()
    }
}

fn raw(object: Option<cf::Object>) -> Raw {
    object.map_or(null_mut(), cf::Object::into_raw)
}

fn dictionary(entries: &[(&str, cf::Object)]) -> cf::Object {
    let keys: Vec<cf::Object> = entries.iter().map(|(key, _)| cf::string(key)).collect();
    let pairs: Vec<(&cf::Object, &cf::Object)> = keys
        .iter()
        .zip(entries)
        .map(|(key, (_, value))| (key, value))
        .collect();
    cf::dictionary(&pairs)
}

fn space_dictionary(record: &SpaceRecord) -> cf::Object {
    // A Space without a UUID is listed with an empty string.
    fn uuid_value(uuid: Option<SpaceUuid>) -> cf::Object {
        cf::string(&uuid.map(|uuid| uuid.to_string()).unwrap_or_default())
    }

    let id = record.id.0 as i64;
    dictionary(&[
        ("ManagedSpaceID", cf::number_i64(id)),
        ("id64", cf::number_i64(id)),
        ("type", cf::number(record.kind.into())),
        ("uuid", uuid_value(record.uuid)),
        ("wsid", cf::number_i64(id)),
    ])
}

fn managed_display_array(layout: &ManagedDisplay) -> cf::Object {
    let spaces: Vec<cf::Object> = layout.spaces.iter().map(space_dictionary).collect();
    let display = dictionary(&[
        (
            "Display Identifier",
            cf::string(&layout.identifier.to_string()),
        ),
        ("Current Space", space_dictionary(&layout.current)),
        ("Spaces", array_of(spaces)),
    ]);
    array_of(vec![display])
}

fn array_of(items: Vec<cf::Object>) -> cf::Object {
    cf::array(&items.iter().collect::<Vec<_>>())
}

// The CF arguments below are checked for null and type by the `cf` readers. The caller
// of each exported function guarantees that a non-null argument is a live CF object.

pub(crate) fn display_identifier() -> String {
    DisplayUuid::of(DisplayId::MAIN).to_string()
}

/// The display a caller names. Names that are not UUIDs match no display.
#[allow(unsafe_code)]
fn display_argument(display: Raw) -> Option<DisplayUuid> {
    // SAFETY: the caller passes null or a live CoreFoundation object.
    unsafe { cf::read_string(display) }?.parse().ok()
}

#[allow(unsafe_code)]
fn space_ids(array: Raw) -> Option<Vec<SpaceId>> {
    // SAFETY: the caller passes null or a live CoreFoundation object.
    unsafe { cf::read_i64_array(array) }?
        .into_iter()
        .map(|id| u64::try_from(id).ok().map(SpaceId))
        .collect()
}

#[allow(unsafe_code)]
fn u32_values(array: Raw) -> Option<Vec<u32>> {
    // SAFETY: the caller passes null or a live CoreFoundation object.
    unsafe { cf::read_i64_array(array) }?
        .into_iter()
        .map(|value| u32::try_from(value).ok())
        .collect()
}

fn window_ids(array: Raw) -> Option<Vec<WindowId>> {
    Some(u32_values(array)?.into_iter().map(WindowId).collect())
}

fn space_numbers(ids: Vec<SpaceId>) -> Raw {
    let numbers: Vec<cf::Object> = ids
        .into_iter()
        .map(|id| cf::number_i64(id.0 as i64))
        .collect();
    array_of(numbers).into_raw()
}

abi! {
    // Big Sur: (u32 cid) -> u64, the mode in the low dword; 0x7fff24c63e4e.
    fn SLSGetSpaceManagementMode(cid: ConnectionId) -> u64 {
        debug!(cid = cid.0, mode = MANAGEMENT_MODE, "SLSGetSpaceManagementMode");
        u64::from(MANAGEMENT_MODE)
    }
    // Big Sur: (u32 cid) -> CFArrayRef (+1); 0x7fff24c63f60.
    fn SLSCopyManagedDisplaySpaces(cid: ConnectionId) -> Raw {
        let Ok(layout) = skylight().space_request::<ManagedDisplay>(Request::ManagedDisplay) else {
            return null_mut();
        };
        debug!(cid = cid.0, spaces = layout.spaces.len(), current = layout.current.id.0, "SLSCopyManagedDisplaySpaces");
        managed_display_array(&layout).into_raw()
    }
    // Big Sur: (u32 cid) -> CFArrayRef of identifier strings (+1); 0x7fff24c64312.
    fn SLSCopyManagedDisplays(cid: ConnectionId) -> Raw {
        let identifier = display_identifier();
        debug!(cid = cid.0, %identifier, "SLSCopyManagedDisplays");
        array_of(vec![cf::string(&identifier)]).into_raw()
    }
    // Big Sur: (u32 cid) -> u64; the argument is ignored and the main connection used; 0x7fff24beca43.
    fn SLSGetActiveSpace(cid: ConnectionId) -> SpaceId {
        let current = skylight().space_request::<SpaceId>(Request::Current).unwrap_or_default();
        debug!(cid = cid.0, current = current.0, "SLSGetActiveSpace");
        current
    }
    // Big Sur: (u32 cid, CFStringRef display) -> u64; 0x7fff24c64b1a.
    fn SLSManagedDisplayGetCurrentSpace(cid: ConnectionId, display: Raw) -> SpaceId {
        let known = display_argument(display) == Some(DisplayUuid::of(DisplayId::MAIN));
        let current = if known {
            skylight().space_request::<SpaceId>(Request::Current).unwrap_or_default()
        } else {
            SpaceId::default()
        };
        debug!(cid = cid.0, known, current = current.0, "SLSManagedDisplayGetCurrentSpace");
        current
    }
    // Big Sur: (u32 cid, CFStringRef display, u64 sid), request only; 0x7fff24c64c52.
    fn SLSManagedDisplaySetCurrentSpace(cid: ConnectionId, display: Raw, space_id: SpaceId) -> i32 {
        let result = match display_argument(display) {
            Some(display) => skylight().space_request(Request::SetCurrent { display, space: space_id }),
            None => Err(Error::UnknownDisplay),
        };
        debug!(cid = cid.0, space_id = space_id.0, ok = result.is_ok(), "SLSManagedDisplaySetCurrentSpace");
        status(result)
    }
    // Big Sur: (u32 cid, CFStringRef display, u8 animating), request only; 0x7fff24c64e21.
    fn SLSManagedDisplaySetIsAnimating(cid: ConnectionId, _: Raw, animating: u8) -> i32 {
        debug!(cid = cid.0, animating, "SLSManagedDisplaySetIsAnimating");
        0
    }
    // Big Sur: (u32 cid, CGRect rect on the stack) -> CFStringRef (+1); 0x7fff24c64679.
    fn SLSCopyBestManagedDisplayForRect(cid: ConnectionId, _: Rect) -> Raw {
        let identifier = display_identifier();
        debug!(cid = cid.0, %identifier, "SLSCopyBestManagedDisplayForRect");
        cf::string(&identifier).into_raw()
    }
    // Big Sur: (u32 cid, u64 sid) -> CFStringRef (+1), NULL for an unknown Space; 0x7fff24c649b2.
    fn SLSCopyManagedDisplayForSpace(cid: ConnectionId, space_id: SpaceId) -> Raw {
        let identifier = skylight().space_request::<Option<DisplayUuid>>(Request::DisplayForSpace(space_id)).ok().flatten();
        debug!(cid = cid.0, space_id = space_id.0, found = identifier.is_some(), "SLSCopyManagedDisplayForSpace");
        raw(identifier.map(|uuid| cf::string(&uuid.to_string())))
    }
    // Big Sur: (u32 cid, u32 wid) -> CFStringRef (+1); 0x7fff24c6484a.
    fn SLSCopyManagedDisplayForWindow(cid: ConnectionId, window: WindowId) -> Raw {
        let identifier = display_identifier();
        debug!(cid = cid.0, window = window.0, %identifier, "SLSCopyManagedDisplayForWindow");
        cf::string(&identifier).into_raw()
    }
    // Big Sur: (u32 cid, u64 sid) -> i32; 3 when the request fails; 0x7fff24c628df.
    fn SLSSpaceGetType(cid: ConnectionId, space_id: SpaceId) -> i32 {
        let request = Request::Kind(space_id);
        let kind = skylight().space_request::<Option<SpaceType>>(request).ok().flatten().map_or(UNKNOWN_SPACE_TYPE, i32::from);
        debug!(cid = cid.0, space_id = space_id.0, kind, "SLSSpaceGetType");
        kind
    }
    // Big Sur: (u32 cid, u32 flag, CFDictionaryRef options) -> u64; options are serialized for the
    // server and the type is not visible in the client, so a system Space is created; 0x7fff24c61f49.
    fn SLSSpaceCreate(cid: ConnectionId, flag: u32, _: Raw) -> SpaceId {
        let created = skylight().space_request::<SpaceId>(Request::Create(SpaceType::System));
        let id = created.unwrap_or_default();
        debug!(cid = cid.0, flag, id = id.0, "SLSSpaceCreate");
        id
    }
    // Big Sur: (u32 cid, u64 sid), request only; 0x7fff24c6214d.
    fn SLSSpaceDestroy(cid: ConnectionId, space_id: SpaceId) -> i32 {
        let result = skylight().space_request(Request::Destroy(space_id));
        debug!(cid = cid.0, space_id = space_id.0, ok = result.is_ok(), "SLSSpaceDestroy");
        status(result)
    }
    // Big Sur: (u32 cid, u32 mask) -> CFArrayRef of SInt64 CFNumbers (+1); 0x7fff24c6158a.
    // The WindowServer reads the mask bits. Every mask selects all Spaces here.
    fn SLSCopySpaces(cid: ConnectionId, mask: SpaceMask) -> Raw {
        let Ok(ids) = skylight().space_request::<Vec<SpaceId>>(Request::List(mask)) else {
            return null_mut();
        };
        debug!(cid = cid.0, mask = mask.0, count = ids.len(), "SLSCopySpaces");
        space_numbers(ids)
    }
    // Big Sur: (u32 cid, u32 mask, CFArrayRef of u32 window numbers) -> CFArrayRef of SInt64 (+1); 0x7fff24c6170a.
    fn SLSCopySpacesForWindows(cid: ConnectionId, mask: SpaceMask, windows: Raw) -> Raw {
        let Some(windows) = window_ids(windows) else {
            debug!(cid = cid.0, mask = mask.0, "SLSCopySpacesForWindows rejected its windows");
            return null_mut();
        };
        let window_count = windows.len();
        let Ok(ids) = skylight().space_request::<Vec<SpaceId>>(Request::ForWindows {
            mask,
            windows,
        }) else {
            return null_mut();
        };
        debug!(cid = cid.0, mask = mask.0, windows = window_count, count = ids.len(), "SLSCopySpacesForWindows");
        space_numbers(ids)
    }
    // Big Sur: (u32 cid, CFArrayRef of u32 windows, CFArrayRef of u64 Spaces), request only; 0x7fff24c60b91.
    fn SLSAddWindowsToSpaces(cid: ConnectionId, windows: Raw, spaces: Raw) -> i32 {
        let result = match (window_ids(windows), space_ids(spaces)) {
            (Some(windows), Some(spaces)) => skylight().space_request(Request::AddWindows { windows, spaces }),
            _ => Err(Error::UnknownSpace),
        };
        debug!(cid = cid.0, ok = result.is_ok(), "SLSAddWindowsToSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u32 windows, CFArrayRef of u64 Spaces), request only; 0x7fff24c60dba.
    fn SLSRemoveWindowsFromSpaces(cid: ConnectionId, windows: Raw, spaces: Raw) -> i32 {
        let result = match (window_ids(windows), space_ids(spaces)) {
            (Some(windows), Some(spaces)) => skylight().space_request(Request::RemoveWindows { windows, spaces }),
            _ => Err(Error::UnknownSpace),
        };
        debug!(cid = cid.0, ok = result.is_ok(), "SLSRemoveWindowsFromSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u64 Spaces), request only; 0x7fff24c612fc.
    fn SLSShowSpaces(cid: ConnectionId, spaces: Raw) -> i32 {
        let result = match space_ids(spaces) {
            Some(spaces) => skylight().space_request(Request::SetShown { spaces, shown: true }),
            None => Err(Error::UnknownSpace),
        };
        debug!(cid = cid.0, ok = result.is_ok(), "SLSShowSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u64 Spaces), request only; 0x7fff24c6143f.
    fn SLSHideSpaces(cid: ConnectionId, spaces: Raw) -> i32 {
        let result = match space_ids(spaces) {
            Some(spaces) => skylight().space_request(Request::SetShown { spaces, shown: false }),
            None => Err(Error::UnknownSpace),
        };
        debug!(cid = cid.0, ok = result.is_ok(), "SLSHideSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, i32 level), request only; 0x7fff24c63892.
    fn SLSSpaceSetAbsoluteLevel(cid: ConnectionId, space_id: SpaceId, level: SpaceLevel) -> i32 {
        let result = skylight().space_request(Request::SetLevel { space: space_id, level });
        debug!(cid = cid.0, space_id = space_id.0, level = level.0, ok = result.is_ok(), "SLSSpaceSetAbsoluteLevel");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid) -> i32; 0 when the request fails; 0x7fff24c6376d.
    fn SLSSpaceGetAbsoluteLevel(cid: ConnectionId, space_id: SpaceId) -> SpaceLevel {
        let request = Request::Level(space_id);
        let level = skylight().space_request::<SpaceLevel>(request).unwrap_or_default();
        debug!(cid = cid.0, space_id = space_id.0, level = level.0, "SLSSpaceGetAbsoluteLevel");
        level
    }
    // Big Sur: (u32 cid, u64 sid, CFStringRef name or NULL), request only; 0x7fff24c62773.
    fn SLSSpaceSetName(cid: ConnectionId, space_id: SpaceId, name: Raw) -> i32 {
        // SAFETY: the caller passes null or a live CoreFoundation object.
        let name = if name.is_null() { Some(None) } else { unsafe { cf::read_string(name) }.map(Some) };
        let result = match name {
            Some(name) => skylight().space_request(Request::SetName { space: space_id, name }),
            None => Err(Error::InvalidType),
        };
        debug!(cid = cid.0, space_id = space_id.0, ok = result.is_ok(), "SLSSpaceSetName");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid) -> CFStringRef (+1), NULL when unnamed or on failure; 0x7fff24c625d8.
    fn SLSSpaceCopyName(cid: ConnectionId, space_id: SpaceId) -> Raw {
        let name = skylight().space_request::<Option<String>>(Request::Name(space_id)).ok().flatten();
        debug!(cid = cid.0, space_id = space_id.0, named = name.is_some(), "SLSSpaceCopyName");
        raw(name.as_deref().map(cf::string))
    }
    // Big Sur: (u32 cid, u64 sid) -> CFArrayRef of SInt32 CFNumbers (+1), NULL on failure; 0x7fff24c62c6c.
    fn SLSSpaceCopyOwners(cid: ConnectionId, space_id: SpaceId) -> Raw {
        let owners = skylight().space_request::<Vec<SpaceOwner>>(Request::Owners(space_id));
        debug!(cid = cid.0, space_id = space_id.0, ok = owners.is_ok(), "SLSSpaceCopyOwners");
        match owners {
            Ok(owners) => {
                let numbers: Vec<cf::Object> = owners.iter().map(|owner| cf::number(owner.0 as i32)).collect();
                array_of(numbers).into_raw()
            }
            Err(_) => null_mut(),
        }
    }
    // Big Sur: (u32 cid, u64 sid, CFArrayRef of u32 owners), request only; 0x7fff24c62ddf.
    fn SLSSpaceSetOwners(cid: ConnectionId, space_id: SpaceId, owners: Raw) -> i32 {
        let result = match u32_values(owners) {
            Some(owners) => {
                let owners = owners.into_iter().map(SpaceOwner).collect();
                skylight().space_request(Request::SetOwners { space: space_id, owners })
            }
            None => Err(Error::UnknownSpace),
        };
        debug!(cid = cid.0, space_id = space_id.0, ok = result.is_ok(), "SLSSpaceSetOwners");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, u32 owner), request only; 0x7fff24c62f3f.
    fn SLSSpaceAddOwner(cid: ConnectionId, space_id: SpaceId, owner: SpaceOwner) -> i32 {
        let result = skylight().space_request(Request::AddOwner { space: space_id, owner });
        debug!(cid = cid.0, space_id = space_id.0, owner = owner.0, ok = result.is_ok(), "SLSSpaceAddOwner");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, u32 owner), request only; 0x7fff24c62fdf.
    fn SLSSpaceRemoveOwner(cid: ConnectionId, space_id: SpaceId, owner: SpaceOwner) -> i32 {
        let result = skylight().space_request(Request::RemoveOwner { space: space_id, owner });
        debug!(cid = cid.0, space_id = space_id.0, owner = owner.0, ok = result.is_ok(), "SLSSpaceRemoveOwner");
        status(result)
    }
}

#[cfg(test)]
#[allow(
    unsafe_code,
    clippy::multiple_unsafe_ops_per_block,
    clippy::undocumented_unsafe_blocks
)]
mod tests {
    use super::*;

    unsafe fn text(object: Raw) -> Option<String> {
        unsafe { cf::read_string(object) }
    }

    #[test]
    fn managed_display_spaces_layout() {
        unsafe {
            let user = SpaceRecord {
                id: SpaceId::USER,
                kind: SpaceType::User,
                uuid: None,
            };
            let layout = ManagedDisplay {
                identifier: DisplayUuid::of(DisplayId::MAIN),
                current: user.clone(),
                spaces: vec![user],
            };
            let result = managed_display_array(&layout);
            let result = result.as_raw();
            assert_eq!(cf::array_count(result), Some(1));
            let display = cf::array_item(result, 0);
            let identifier = cf::dictionary_value(display, "Display Identifier");
            assert_eq!(
                text(identifier).as_deref(),
                Some("A4DA117B-2067-4430-8001-000000000001")
            );
            let spaces = cf::dictionary_value(display, "Spaces");
            assert!(cf::array_count(spaces).unwrap() >= 1);
            let first = cf::array_item(spaces, 0);
            let current = cf::dictionary_value(display, "Current Space");
            for key in ["ManagedSpaceID", "id64", "wsid"] {
                assert_eq!(cf::read_i64(cf::dictionary_value(first, key)), Some(1));
                assert_eq!(cf::read_i64(cf::dictionary_value(current, key)), Some(1));
            }
            assert_eq!(cf::read_i64(cf::dictionary_value(first, "type")), Some(0));
            assert_eq!(
                text(cf::dictionary_value(first, "uuid")).as_deref(),
                Some("")
            );
            let managed = SLSCopyManagedDisplays(ConnectionId(0x10001));
            assert_eq!(cf::array_count(managed), Some(1));
            assert_eq!(text(cf::array_item(managed, 0)), text(identifier));
        }
    }
}
