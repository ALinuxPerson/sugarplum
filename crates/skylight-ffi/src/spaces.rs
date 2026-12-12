//! Spaces C ABI over `a4d_skylight::space`. Dock owns Spaces on macOS and the
//! WindowServer keeps their state. Here the state is one model per process.
//!
//! Each signature cites the Big Sur 20G1443 x86_64 dyld shared cache address.
//! Functions that send a request without reading a reply are void in SkyLight.
//! They return a CGError-style status here, which callers ignore.

use a4d_skylight::space::{self, Error, MANAGEMENT_MODE, SpaceRecord, TYPE_SYSTEM, Value};
use a4d_sys::{
    cf,
    darwin::{Raw, Rect},
};
use std::ptr::null_mut;

const FAILURE: i32 = 1000;

macro_rules! debug {
    ($($fields:tt)*) => {
        crate::logging::with_logging(|| tracing::debug!($($fields)*))
    };
}

fn status(result: Result<(), Error>) -> i32 {
    if result.is_ok() { 0 } else { FAILURE }
}

fn raw(object: Option<cf::Object>) -> Raw {
    object.map_or(null_mut(), cf::Object::into_raw)
}

fn value_object(value: &Value) -> cf::Object {
    match value {
        Value::Int64(number) => cf::number_i64(*number),
        Value::Int(number) => cf::number(*number),
        Value::Str(text) => cf::string(text),
    }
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
    let entries: Vec<(&str, cf::Object)> = record
        .entries()
        .into_iter()
        .map(|(key, value)| (key, value_object(&value)))
        .collect();
    dictionary(&entries)
}

fn array_of(items: Vec<cf::Object>) -> cf::Object {
    cf::array(&items.iter().collect::<Vec<_>>())
}

// The CF arguments below are checked for null and type by the `cf` readers. The caller
// of each exported function guarantees that a non-null argument is a live CF object.

/// A display identifier argument, resolved against the model's identifier.
#[allow(unsafe_code)]
fn display_argument(display: Raw) -> Option<String> {
    let given = unsafe { cf::read_string(display) }?;
    Some(space::with(|model| {
        if model.display().eq_ignore_ascii_case(&given) {
            model.display().to_owned()
        } else {
            given
        }
    }))
}

#[allow(unsafe_code)]
fn space_ids(array: Raw) -> Option<Vec<u64>> {
    unsafe { cf::read_i64_array(array) }?
        .into_iter()
        .map(|id| u64::try_from(id).ok())
        .collect()
}

#[allow(unsafe_code)]
fn window_ids(array: Raw) -> Option<Vec<u32>> {
    unsafe { cf::read_i64_array(array) }?
        .into_iter()
        .map(|id| u32::try_from(id).ok())
        .collect()
}

fn space_numbers(ids: Vec<u64>) -> Raw {
    let numbers: Vec<cf::Object> = ids
        .into_iter()
        .map(|id| cf::number_i64(id as i64))
        .collect();
    array_of(numbers).into_raw()
}

abi! {
    // Big Sur: (u32 cid) -> u64, the mode in the low dword; 0x7fff24c63e4e.
    fn SLSGetSpaceManagementMode(cid: u32) -> u64 {
        debug!(cid, mode = MANAGEMENT_MODE, "SLSGetSpaceManagementMode");
        u64::from(MANAGEMENT_MODE)
    }
    // Big Sur: (u32 cid) -> CFArrayRef (+1); 0x7fff24c63f60.
    fn SLSCopyManagedDisplaySpaces(cid: u32) -> Raw {
        let layout = space::with(|model| model.managed_display());
        debug!(cid, spaces = layout.spaces.len(), current = layout.current.id, "SLSCopyManagedDisplaySpaces");
        let spaces: Vec<cf::Object> = layout.spaces.iter().map(space_dictionary).collect();
        let display = dictionary(&[
            ("Display Identifier", cf::string(&layout.identifier)),
            ("Current Space", space_dictionary(&layout.current)),
            ("Spaces", array_of(spaces)),
        ]);
        array_of(vec![display]).into_raw()
    }
    // Big Sur: (u32 cid) -> CFArrayRef of identifier strings (+1); 0x7fff24c64312.
    fn SLSCopyManagedDisplays(cid: u32) -> Raw {
        let identifier = space::with(|model| model.display().to_owned());
        debug!(cid, %identifier, "SLSCopyManagedDisplays");
        array_of(vec![cf::string(&identifier)]).into_raw()
    }
    // Big Sur: (u32 cid) -> u64; the argument is ignored and the main connection used; 0x7fff24beca43.
    fn SLSGetActiveSpace(cid: u32) -> u64 {
        let current = space::with(|model| model.current());
        debug!(cid, current, "SLSGetActiveSpace");
        current
    }
    // Big Sur: (u32 cid, CFStringRef display) -> u64; 0x7fff24c64b1a.
    fn SLSManagedDisplayGetCurrentSpace(cid: u32, display: Raw) -> u64 {
        let known = display_argument(display).is_some_and(|display| space::with(|model| model.display() == display));
        let current = if known { space::with(|model| model.current()) } else { 0 };
        debug!(cid, known, current, "SLSManagedDisplayGetCurrentSpace");
        current
    }
    // Big Sur: (u32 cid, CFStringRef display, u64 sid), request only; 0x7fff24c64c52.
    fn SLSManagedDisplaySetCurrentSpace(cid: u32, display: Raw, space_id: u64) -> i32 {
        let result = match display_argument(display) {
            Some(display) => space::with(|model| model.set_current(&display, space_id)),
            None => Err(Error::UnknownDisplay),
        };
        debug!(cid, space_id, ok = result.is_ok(), "SLSManagedDisplaySetCurrentSpace");
        status(result)
    }
    // Big Sur: (u32 cid, CFStringRef display, u8 animating), request only; 0x7fff24c64e21.
    fn SLSManagedDisplaySetIsAnimating(cid: u32, _: Raw, animating: u8) -> i32 {
        debug!(cid, animating, "SLSManagedDisplaySetIsAnimating");
        0
    }
    // Big Sur: (u32 cid, CGRect rect on the stack) -> CFStringRef (+1); 0x7fff24c64679.
    fn SLSCopyBestManagedDisplayForRect(cid: u32, _: Rect) -> Raw {
        let identifier = space::with(|model| model.display().to_owned());
        debug!(cid, %identifier, "SLSCopyBestManagedDisplayForRect");
        cf::string(&identifier).into_raw()
    }
    // Big Sur: (u32 cid, u64 sid) -> CFStringRef (+1), NULL for an unknown Space; 0x7fff24c649b2.
    fn SLSCopyManagedDisplayForSpace(cid: u32, space_id: u64) -> Raw {
        let identifier = space::with(|model| model.display_for_space(space_id).map(str::to_owned));
        debug!(cid, space_id, found = identifier.is_some(), "SLSCopyManagedDisplayForSpace");
        raw(identifier.as_deref().map(cf::string))
    }
    // Big Sur: (u32 cid, u32 wid) -> CFStringRef (+1); 0x7fff24c6484a.
    fn SLSCopyManagedDisplayForWindow(cid: u32, window: u32) -> Raw {
        let identifier = space::with(|model| model.display().to_owned());
        debug!(cid, window, %identifier, "SLSCopyManagedDisplayForWindow");
        cf::string(&identifier).into_raw()
    }
    // Big Sur: (u32 cid, u64 sid) -> i32; 3 when the request fails; 0x7fff24c628df.
    fn SLSSpaceGetType(cid: u32, space_id: u64) -> i32 {
        let kind = space::with(|model| model.kind(space_id)).unwrap_or(3);
        debug!(cid, space_id, kind, "SLSSpaceGetType");
        kind
    }
    // Big Sur: (u32 cid, u32 flag, CFDictionaryRef options) -> u64; options are serialized for the
    // server and the type is not visible in the client, so a system Space is created; 0x7fff24c61f49.
    fn SLSSpaceCreate(cid: u32, flag: u32, _: Raw) -> u64 {
        let created = space::with(|model| model.create(TYPE_SYSTEM));
        let id = created.unwrap_or(0);
        debug!(cid, flag, id, "SLSSpaceCreate");
        id
    }
    // Big Sur: (u32 cid, u64 sid), request only; 0x7fff24c6214d.
    fn SLSSpaceDestroy(cid: u32, space_id: u64) -> i32 {
        let result = space::with(|model| model.destroy(space_id));
        debug!(cid, space_id, ok = result.is_ok(), "SLSSpaceDestroy");
        status(result)
    }
    // Big Sur: (u32 cid, u32 mask) -> CFArrayRef of SInt64 CFNumbers (+1); 0x7fff24c6158a.
    // The WindowServer reads the mask bits. Every mask selects all Spaces here.
    fn SLSCopySpaces(cid: u32, mask: u32) -> Raw {
        let ids = space::with(|model| model.list(mask));
        debug!(cid, mask, count = ids.len(), "SLSCopySpaces");
        space_numbers(ids)
    }
    // Big Sur: (u32 cid, u32 mask, CFArrayRef of u32 window numbers) -> CFArrayRef of SInt64 (+1); 0x7fff24c6170a.
    fn SLSCopySpacesForWindows(cid: u32, mask: u32, windows: Raw) -> Raw {
        let Some(windows) = window_ids(windows) else {
            debug!(cid, mask, "SLSCopySpacesForWindows rejected its windows");
            return null_mut();
        };
        let ids = space::with(|model| model.spaces_for_windows(mask, &windows));
        debug!(cid, mask, windows = windows.len(), count = ids.len(), "SLSCopySpacesForWindows");
        space_numbers(ids)
    }
    // Big Sur: (u32 cid, CFArrayRef of u32 windows, CFArrayRef of u64 Spaces), request only; 0x7fff24c60b91.
    fn SLSAddWindowsToSpaces(cid: u32, windows: Raw, spaces: Raw) -> i32 {
        let result = match (window_ids(windows), space_ids(spaces)) {
            (Some(windows), Some(spaces)) => space::with(|model| model.add_windows(&windows, &spaces)),
            _ => Err(Error::UnknownSpace),
        };
        debug!(cid, ok = result.is_ok(), "SLSAddWindowsToSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u32 windows, CFArrayRef of u64 Spaces), request only; 0x7fff24c60dba.
    fn SLSRemoveWindowsFromSpaces(cid: u32, windows: Raw, spaces: Raw) -> i32 {
        let result = match (window_ids(windows), space_ids(spaces)) {
            (Some(windows), Some(spaces)) => space::with(|model| model.remove_windows(&windows, &spaces)),
            _ => Err(Error::UnknownSpace),
        };
        debug!(cid, ok = result.is_ok(), "SLSRemoveWindowsFromSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u64 Spaces), request only; 0x7fff24c612fc.
    fn SLSShowSpaces(cid: u32, spaces: Raw) -> i32 {
        let result = match space_ids(spaces) {
            Some(spaces) => space::with(|model| model.set_shown(&spaces, true)),
            None => Err(Error::UnknownSpace),
        };
        debug!(cid, ok = result.is_ok(), "SLSShowSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, CFArrayRef of u64 Spaces), request only; 0x7fff24c6143f.
    fn SLSHideSpaces(cid: u32, spaces: Raw) -> i32 {
        let result = match space_ids(spaces) {
            Some(spaces) => space::with(|model| model.set_shown(&spaces, false)),
            None => Err(Error::UnknownSpace),
        };
        debug!(cid, ok = result.is_ok(), "SLSHideSpaces");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, i32 level), request only; 0x7fff24c63892.
    fn SLSSpaceSetAbsoluteLevel(cid: u32, space_id: u64, level: i32) -> i32 {
        let result = space::with(|model| model.set_level(space_id, level));
        debug!(cid, space_id, level, ok = result.is_ok(), "SLSSpaceSetAbsoluteLevel");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid) -> i32; 0 when the request fails; 0x7fff24c6376d.
    fn SLSSpaceGetAbsoluteLevel(cid: u32, space_id: u64) -> i32 {
        let level = space::with(|model| model.level(space_id)).unwrap_or(0);
        debug!(cid, space_id, level, "SLSSpaceGetAbsoluteLevel");
        level
    }
    // Big Sur: (u32 cid, u64 sid, CFStringRef name or NULL), request only; 0x7fff24c62773.
    fn SLSSpaceSetName(cid: u32, space_id: u64, name: Raw) -> i32 {
        let name = if name.is_null() { Some(None) } else { unsafe { cf::read_string(name) }.map(Some) };
        let result = match name {
            Some(name) => space::with(|model| model.set_name(space_id, name)),
            None => Err(Error::InvalidType),
        };
        debug!(cid, space_id, ok = result.is_ok(), "SLSSpaceSetName");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid) -> CFStringRef (+1), NULL when unnamed or on failure; 0x7fff24c625d8.
    fn SLSSpaceCopyName(cid: u32, space_id: u64) -> Raw {
        let name = space::with(|model| model.name(space_id).ok().flatten().map(str::to_owned));
        debug!(cid, space_id, named = name.is_some(), "SLSSpaceCopyName");
        raw(name.as_deref().map(cf::string))
    }
    // Big Sur: (u32 cid, u64 sid) -> CFArrayRef of SInt32 CFNumbers (+1), NULL on failure; 0x7fff24c62c6c.
    fn SLSSpaceCopyOwners(cid: u32, space_id: u64) -> Raw {
        let owners = space::with(|model| model.owners(space_id).map(<[u32]>::to_vec));
        debug!(cid, space_id, ok = owners.is_ok(), "SLSSpaceCopyOwners");
        match owners {
            Ok(owners) => {
                let numbers: Vec<cf::Object> = owners.iter().map(|owner| cf::number(*owner as i32)).collect();
                array_of(numbers).into_raw()
            }
            Err(_) => null_mut(),
        }
    }
    // Big Sur: (u32 cid, u64 sid, CFArrayRef of u32 owners), request only; 0x7fff24c62ddf.
    fn SLSSpaceSetOwners(cid: u32, space_id: u64, owners: Raw) -> i32 {
        let result = match window_ids(owners) {
            Some(owners) => space::with(|model| model.set_owners(space_id, &owners)),
            None => Err(Error::UnknownSpace),
        };
        debug!(cid, space_id, ok = result.is_ok(), "SLSSpaceSetOwners");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, u32 owner), request only; 0x7fff24c62f3f.
    fn SLSSpaceAddOwner(cid: u32, space_id: u64, owner: u32) -> i32 {
        let result = space::with(|model| model.add_owner(space_id, owner));
        debug!(cid, space_id, owner, ok = result.is_ok(), "SLSSpaceAddOwner");
        status(result)
    }
    // Big Sur: (u32 cid, u64 sid, u32 owner), request only; 0x7fff24c62fdf.
    fn SLSSpaceRemoveOwner(cid: u32, space_id: u64, owner: u32) -> i32 {
        let result = space::with(|model| model.remove_owner(space_id, owner));
        debug!(cid, space_id, owner, ok = result.is_ok(), "SLSSpaceRemoveOwner");
        status(result)
    }
}

#[cfg(test)]
#[allow(unsafe_code)]
mod tests {
    use super::*;

    unsafe fn text(object: Raw) -> Option<String> {
        unsafe { cf::read_string(object) }
    }

    #[test]
    fn managed_display_spaces_layout() {
        unsafe {
            let result = SLSCopyManagedDisplaySpaces(0x10001);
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
            let managed = SLSCopyManagedDisplays(0x10001);
            assert_eq!(cf::array_count(managed), Some(1));
            assert_eq!(text(cf::array_item(managed, 0)), text(identifier));
        }
    }

    #[test]
    fn space_lifecycle_through_the_abi() {
        unsafe {
            let id = SLSSpaceCreate(0x10001, 1, null_mut());
            assert!(id >= 2);
            assert_eq!(SLSSpaceGetType(0x10001, id), 2);
            assert_eq!(SLSSpaceGetType(0x10001, 9999), 3);
            let name = cf::string("Test");
            assert_eq!(SLSSpaceSetName(0x10001, id, name.as_raw()), 0);
            assert_eq!(text(SLSSpaceCopyName(0x10001, id)).as_deref(), Some("Test"));
            assert!(SLSSpaceCopyName(0x10001, 9999).is_null());
            assert_eq!(SLSSpaceSetAbsoluteLevel(0x10001, id, -3), 0);
            assert_eq!(SLSSpaceGetAbsoluteLevel(0x10001, id), -3);
            assert_eq!(SLSSpaceAddOwner(0x10001, id, 42), 0);
            let owners = SLSSpaceCopyOwners(0x10001, id);
            assert_eq!(cf::read_i64_array(owners), Some(vec![42]));

            let windows = cf::array(&[&cf::number(77)]);
            let spaces = cf::array(&[&cf::number_i64(id as i64)]);
            assert_eq!(
                SLSAddWindowsToSpaces(0x10001, windows.as_raw(), spaces.as_raw()),
                0
            );
            let found = SLSCopySpacesForWindows(0x10001, 7, windows.as_raw());
            assert_eq!(cf::read_i64_array(found), Some(vec![id as i64]));
            assert_eq!(SLSShowSpaces(0x10001, spaces.as_raw()), 0);
            assert_eq!(SLSHideSpaces(0x10001, spaces.as_raw()), 0);
            assert_eq!(SLSShowSpaces(0x10001, null_mut()), FAILURE);

            let all = cf::read_i64_array(SLSCopySpaces(0x10001, 7)).unwrap();
            assert!(all.contains(&1) && all.contains(&(id as i64)));
            assert_eq!(SLSSpaceDestroy(0x10001, id), 0);
            assert_eq!(SLSSpaceDestroy(0x10001, id), FAILURE);
            assert_eq!(SLSSpaceDestroy(0x10001, 1), FAILURE);
            assert!(SLSCopyManagedDisplayForSpace(0x10001, id).is_null());
            assert_eq!(SLSGetActiveSpace(0x10001), 1);
            assert_eq!(SLSGetSpaceManagementMode(0x10001), 1);
        }
    }
}
