use std::ptr::null_mut;
use sugarplum_models::{CgError, DisplayConfig, DisplayId, DisplayUuid};
use sugarplum_skylight::{bitmap, display};
use sugarplum_sys::{
    cf,
    darwin::{Point, Raw, Rect, Size},
};

use super::{logging::with_logging, skylight, write_out};

fn display_config() -> DisplayConfig {
    with_logging(|| skylight().display_config())
}

const MAIN_DISPLAY_ID: u32 = DisplayId::MAIN.0;

/// Apple's argument check: kCGErrorIllegalArgument (1001) without a queue or without a power-state option bit (0x3c6).
const fn power_state_registration_status(options: u32, has_queue: bool) -> i32 {
    if has_queue && options & 0x3c6 != 0 {
        0
    } else {
        CgError::IllegalArgument.code()
    }
}

fn raw(object: Option<cf::Object>) -> Raw {
    object.map_or(null_mut(), cf::Object::into_raw)
}

abi! {
    fn SLMainDisplayID() -> u32 {
        MAIN_DISPLAY_ID
    }
    // SAFETY: this export's pointer contract is the callee's, which checks for null.
    fn SLSMainDisplayID() -> u32 { unsafe { SLMainDisplayID() } }
    fn SLSDisplayChangedSeed() -> u32 { 1 }
    fn SLSGetNumberOfDisplays() -> u32 { 1 }
    fn SLSGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        if max > 0 {
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(displays, MAIN_DISPLAY_ID) };
        }
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(count, 1) };
        0
    }
    fn SLSGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    // Big Sur: (u32 max, u32 *displays, u32 *count) -> i32 (0); 0x7fff24d04be6. The count is
    // written only if the pointer is non-null.
    fn SLGetActiveDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    // Big Sur: same ABI as SLGetActiveDisplayList; 0x7fff24d04c37.
    fn SLGetOnlineDisplayList(max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSGetOnlineDisplayList(max, displays, count) }
    }
    fn SLGetDisplaysWithPoint(point: Point, max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        let display = display_config();
        if (0.0..f64::from(display.width)).contains(&point.x)
            && (0.0..f64::from(display.height)).contains(&point.y) {
            // SAFETY: this export's pointer contract is the callee's, which checks for null.
            unsafe { SLSGetActiveDisplayList(max, displays, count) }
        } else {
            // SAFETY: the out-pointer is null or the caller's storage for this value.
            unsafe { write_out(count, 0) };
            0
        }
    }
    fn SLGetDisplaysWithRect(_: Rect, max: u32, displays: *mut u32, count: *mut u32) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSGetActiveDisplayList(max, displays, count) }
    }
    fn SLDisplayIsActive(id: u32) -> u32 { u32::from(id == MAIN_DISPLAY_ID) }
    fn SLDisplayBounds(_: u32) -> Rect {
        let display = display_config();
        Rect {
            origin: Point::default(),
            size: Size { width: display.width.into(), height: display.height.into() },
        }
    }
    fn SLSGetDisplayBounds(display: u32, rect: *mut Rect) -> i32 {
        // SAFETY: the export takes no pointers.
        let bounds = unsafe { SLDisplayBounds(display) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(rect, bounds) };
        0
    }
    fn SLSGetDockRectWithOrientation(_: u32, rect: *mut Rect, orientation: *mut i32, reason: *mut i32) -> i32 {
        let Some((dock, dock_orientation, dock_reason)) = with_logging(|| skylight().dock_bounds()) else {
            return CgError::IllegalArgument.code();
        };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(rect, dock) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(orientation, dock_orientation.0) };
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(reason, dock_reason.0) };
        0
    }
    fn SLSGetCurrentDisplayMode(_: u32, mode: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(mode, 0) };
        0
    }
    fn SLSGetDisplayModeDescriptionOfLength(_: u32, _: i32, description: Raw, length: u32) -> i32 {
        if description.is_null() { return CgError::Failure.code(); }
        let length = length as usize;
        let bytes = display::mode_description(display_config(), length);
        // SAFETY: the caller's buffer holds `length` bytes and does not overlap ours.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), description.cast(), length.min(bytes.len())) };
        0
    }
    // Big Sur: (u32 display, i32 *count) -> CGError; our display has exactly one mode.
    fn SLSGetNumberOfDisplayModes(_: u32, count: *mut i32) -> i32 {
        if count.is_null() { return CgError::Failure.code(); }
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { count.write(1) };
        0
    }
    // Big Sur: (u32 display, void *buf, i32 *count in capacity / out written, i32 length) -> CGError.
    fn SLSGetDisplayModeDescriptionsOfLength(_: u32, buf: Raw, count: *mut i32, length: i32) -> i32 {
        if count.is_null() { return CgError::Failure.code(); }
        // SAFETY: `count` is non-null and holds the buffer's capacity.
        let capacity = unsafe { count.read() };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { count.write(0) };
        if capacity <= 0 || buf.is_null() || length <= 0 { return 0; }
        let length = length as usize;
        let bytes = display::mode_description(display_config(), length);
        let copied = length.min(bytes.len());
        let buf = buf.cast::<u8>();
        // SAFETY: the caller's buffer holds `length` bytes and does not overlap ours.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, copied) };
        // `copied` is at most `length`, so this stays within the caller's buffer.
        // SAFETY: `copied` is at most `length`, so this stays within the caller's buffer.
        let rest = unsafe { buf.add(copied) };
        // SAFETY: `rest` has `length - copied` writable bytes left.
        unsafe { std::ptr::write_bytes(rest, 0, length - copied) };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { count.write(1) };
        0
    }
    fn SLDisplayCopyAllDisplayModes(_: u32, _: Raw) -> Raw {
        cf::array(&[&cf::number(0)]).into_raw()
    }
    fn SLDisplayModeGetIOFlags(_: Raw) -> u32 { (1 << 25) | 7 }
    fn SLDisplayModeGetPixelsWide(_: Raw) -> usize { display_config().width as usize }
    fn SLDisplayModeGetPixelsHigh(_: Raw) -> usize { display_config().height as usize }
    fn SLSDisplayGetCurrentHeadroom(_: u32) -> f32 { 1.0 }
    fn SLSDisplayGetPotentialHeadroom(_: u32) -> f32 { 1.0 }
    fn SLSDisplayGetReferenceHeadroom(_: u32) -> f32 { 1.0 }
    // Big Sur: (i32, i32) -> i32. No appearance themes per environment.
    fn SLSAppearanceThemeForEnvironment(_: i32, _: i32) -> i32 { 0 }
    // Big Sur: (u32 display, u32 index) -> CFTypeRef (+1). There are no display presets.
    fn SLSDisplayCopyPreset(display_id: u32, index: u32) -> Raw {
        crate::logging::with_logging(|| tracing::debug!(display_id, index, "SLSDisplayCopyPreset: no presets"));
        null_mut()
    }
    // Big Sur: (u32 display) -> i32; -1 on failure.
    fn SLSDisplayGetActivePresetIndex(display_id: u32) -> i32 {
        crate::logging::with_logging(|| tracing::debug!(display_id, "SLSDisplayGetActivePresetIndex: no presets"));
        -1
    }
    // Big Sur: (callback, refcon, u32 options, dispatch_queue_t) -> CGError. The display never changes power state,
    // so a valid registration is accepted and never called back.
    fn SLSDisplayManagerRegisterPowerStateNotificationOptions(callback: Raw, refcon: Raw, options: u32, queue: Raw) -> i32 {
        let status = power_state_registration_status(options, !queue.is_null());
        crate::logging::with_logging(|| tracing::debug!(
            callback = ?callback, refcon = ?refcon, options, status,
            "SLSDisplayManagerRegisterPowerStateNotificationOptions"
        ));
        status
    }
    // Big Sur: (u32 options) -> CGError.
    fn SLSDisplayManagerUnregisterPowerStateNotificationOptions(options: u32) -> i32 {
        let status = power_state_registration_status(options, true);
        crate::logging::with_logging(|| tracing::debug!(options, status, "SLSDisplayManagerUnregisterPowerStateNotificationOptions"));
        status
    }
    // Big Sur: (u32 display, float *underscan) -> CGError. There is no underscan on our display.
    fn SLSDisplayGetUnderscan(_: u32, underscan: *mut f32) -> i32 {
        if underscan.is_null() { return CgError::IllegalArgument.code(); }
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { underscan.write(0.0) };
        0
    }
    // Big Sur: (u32 display, u32 *, u32 *, u32 *) -> CGError; Apple zeroes the three 4-byte outputs first.
    fn SLSDisplayGetUnderscanParameters(_: u32, a: *mut u32, b: *mut u32, c: *mut u32) -> i32 {
        if a.is_null() || b.is_null() || c.is_null() { return CgError::IllegalArgument.code(); }
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { a.write(0) };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { b.write(0) };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { c.write(0) };
        0
    }
    // Big Sur: (u32 display, float underscan) -> CGError. Underscan cannot be changed.
    fn SLSDisplaySetUnderscan(display_id: u32, underscan: f32) -> i32 {
        crate::logging::with_logging(|| tracing::debug!(display_id, underscan, "SLSDisplaySetUnderscan: unsupported"));
        CgError::IllegalArgument.code()
    }
    fn SLSDisplayManagerRequestDisplaysIdle() -> i32 {
        with_logging(|| skylight().display.request_displays_idle());
        0
    }
    fn SLSCopyDisplayUUID(display: u32, destination: *mut Raw) -> i32 {
        if destination.is_null() { return CgError::Failure.code(); }
        let uuid = raw(cf::uuid(DisplayUuid::of(DisplayId(display)).into_bytes()));
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { destination.write(uuid) };
        if uuid.is_null() { CgError::Failure.code() } else { 0 }
    }
    fn SLSGetDisplayDepth(_: u32, depth: *mut i32) -> i32 {
        // SAFETY: the out-pointer is null or the caller's storage for this value.
        unsafe { write_out(depth, 4) };
        0
    }
    fn SLDisplayCopyColorSpace(_: u32) -> Raw {
        raw(bitmap::color_space())
    }
    fn SLSCopyDisplayColorSpace(display: u32, destination: *mut Raw) -> i32 {
        if destination.is_null() { return CgError::Failure.code(); }
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        let color_space = unsafe { SLDisplayCopyColorSpace(display) };
        // SAFETY: checked non-null above; the caller owns this storage.
        unsafe { destination.write(color_space) };
        if color_space.is_null() { CgError::Failure.code() } else { 0 }
    }
    fn SLSCopyWindowColorSpace(_: u32, _: u32, destination: *mut Raw) -> i32 {
        // SAFETY: this export's pointer contract is the callee's, which checks for null.
        unsafe { SLSCopyDisplayColorSpace(MAIN_DISPLAY_ID, destination) }
    }
    fn SLSessionCopyCurrentDictionary() -> Raw {
        sugarplum_skylight::runtime::session_dictionary().into_raw()
    }
    fn SLSServerPort() -> u32 {
        with_logging(|| skylight().display.server_port())
    }
    fn SLWindowServerCFMachPort() -> Raw {
        raw(skylight().display.window_server_port().map(|(_, object)| object))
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

    #[test]
    fn power_state_argument_checks() {
        assert_eq!(power_state_registration_status(0x2, true), 0);
        assert_eq!(power_state_registration_status(0x3c6, true), 0);
        assert_eq!(power_state_registration_status(0x1, true), 1001);
        assert_eq!(power_state_registration_status(0, true), 1001);
        assert_eq!(power_state_registration_status(0x2, false), 1001);
        unsafe {
            assert_eq!(
                SLSDisplayManagerUnregisterPowerStateNotificationOptions(0x39),
                1001
            );
            assert_eq!(
                SLSDisplayManagerUnregisterPowerStateNotificationOptions(0x40),
                0
            );
            assert_eq!(
                SLSDisplayManagerRegisterPowerStateNotificationOptions(
                    null_mut(),
                    null_mut(),
                    0x4,
                    null_mut()
                ),
                1001
            );
            assert_eq!(SLSDisplayGetActivePresetIndex(1), -1);
            assert!(SLSDisplayCopyPreset(1, 0).is_null());
            assert_eq!(SLSAppearanceThemeForEnvironment(1, 2), 0);
            let mut underscan = 1.0f32;
            assert_eq!(SLSDisplayGetUnderscan(1, null_mut()), 1001);
            assert_eq!(SLSDisplayGetUnderscan(1, &mut underscan), 0);
            assert_eq!(underscan, 0.0);
            let (mut a, mut b, mut c) = (7u32, 8u32, 9u32);
            assert_eq!(
                SLSDisplayGetUnderscanParameters(1, &mut a, &mut b, null_mut()),
                1001
            );
            assert_eq!(
                SLSDisplayGetUnderscanParameters(1, &mut a, &mut b, &mut c),
                0
            );
            assert_eq!((a, b, c), (0, 0, 0));
            assert_eq!(SLSDisplaySetUnderscan(1, 0.5), 1001);
            let mut modes = 9i32;
            assert_eq!(SLSGetNumberOfDisplayModes(1, null_mut()), 1000);
            assert_eq!(SLSGetNumberOfDisplayModes(1, &mut modes), 0);
            assert_eq!(modes, 1);
            let mut single = [0xaau8; 212];
            assert_eq!(
                SLSGetDisplayModeDescriptionOfLength(1, 0, single.as_mut_ptr().cast(), 212),
                0
            );
            let mut plural = [0xaau8; 4 * 212];
            let mut capacity = 0i32;
            assert_eq!(
                SLSGetDisplayModeDescriptionsOfLength(
                    1,
                    plural.as_mut_ptr().cast(),
                    &mut capacity,
                    212
                ),
                0
            );
            assert_eq!(capacity, 0);
            capacity = 4;
            assert_eq!(
                SLSGetDisplayModeDescriptionsOfLength(
                    1,
                    plural.as_mut_ptr().cast(),
                    &mut capacity,
                    212
                ),
                0
            );
            assert_eq!(capacity, 1);
            assert_eq!(plural[..212], single);
            assert_eq!(plural[212], 0xaa);
            assert_eq!(
                SLSGetDisplayModeDescriptionsOfLength(
                    1,
                    plural.as_mut_ptr().cast(),
                    null_mut(),
                    212
                ),
                1000
            );
        }
    }
}
