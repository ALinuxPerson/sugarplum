//! SkyLight's exported data: CFStrings and 32-bit integers under Apple's symbol names.
//!
//! Apps read these symbols directly, so each one holds its value as soon as the library is loaded.
//! `harness/tools/skylight-constants.py` reads this file and compares every value with Big Sur's
//! (20G1443). It expects one constant a line, in the forms used below.
#![allow(non_upper_case_globals)]

use sugarplum_sys::cf::{ConstantString, ConstantStringRef};

/// Export CFStrings. A string with no value given holds its own symbol name.
macro_rules! cf_strings {
    ($($name:ident $(= $value:literal)?;)*) => {
        $(
            #[allow(unsafe_code)]
            #[unsafe(no_mangle)]
            pub(crate) static $name: ConstantStringRef = {
                const TEXT: &str = cf_strings!(@terminated $name $($value)?);

                #[unsafe(link_section = "__TEXT,__cstring,cstring_literals")]
                static BYTES: [u8; TEXT.len()] = *TEXT.as_bytes().first_chunk().unwrap();

                #[unsafe(link_section = "__DATA,__cfstring")]
                static STRING: ConstantString = ConstantString::new(&BYTES);

                ConstantStringRef::new(&STRING)
            };
        )*
    };
    (@terminated $name:ident) => { concat!(stringify!($name), "\0") };
    (@terminated $name:ident $value:literal) => { concat!($value, "\0") };
}

/// Export 32-bit integers, which Big Sur keeps in `__TEXT,__const`.
macro_rules! integers {
    ($($name:ident: $type:ty = $value:literal;)*) => {
        $(
            #[allow(unsafe_code)]
            #[unsafe(no_mangle)]
            static $name: $type = $value;
        )*
    };
}

integers! {
    kSLSCaptureDisablePrompting: u32 = 0x10000;
    kSLSCaptureIgnoreTCCPermissions: u32 = 0x20000;
    kSLSHIDEventTypeDirectTouch: u32 = 0x3b;
    kSLSSpaceAbsoluteLevelDefault: i32 = 0;
    kSLSSpaceAbsoluteLevelSetupAssistant: i32 = 100;
    kSLSSpaceAbsoluteLevelSecurityAgent: i32 = 200;
    kSLSSpaceAbsoluteLevelScreenLock: i32 = 300;
    kSLSSpaceAbsoluteLevelNotificationCenterAtScreenLock: i32 = 400;
    kSLSSpaceAbsoluteLevelBootProgress: i32 = 500;
    kSLSSpaceAbsoluteLevelVoiceOver: i32 = 600;
}

cf_strings! {
    kSLSBrightnessNotificationAttached = "SLSBrightnessNotificationAttached";
    kSLSBrightnessNotificationDetached = "SLSBrightnessNotificationDetached";
    kSLSBrightnessNotificationRequestEDR = "SLSBrightnessNotificationRequestEDR";
    kSLSBrightnessRequestEDRHeadroom = "SLSBrightnessRequestEDRHeadroom";
    kSLSBrightnessRequestRampDuration = "SLSBrightnessRequestRampDuration";
    kSLSDisplayControlNotificationLogicalDisplaysState = "SLSDisplayControlNotificationLogicalDisplaysState";
    kSLSPowerStateNotificationEvent = "DisplayPowerStateChangeEvent";
    kSLSAccessibilityAdjustmentMatrix = "com.apple.SkyLight.kSLSAccessibilityAdjustmentMatrix";
    kSLSAccessibilityTargetDisplay = "com.apple.SkyLight.kSLSAccessibilityAdjustmentTargetDisplay";
    kSLMenuBarTitleMaterialTintColorKey = "menuBarTitleMaterialTintColor";
    kSLSMenuBarRTLKey = "menuBarRTL";
    kSLSBuiltInDevicesKey = "SLBuiltInDeviceIDs";
    kSLSCoordinatedScreenTimeSuppressedNotificationName = "AppleScreenTimeLockout";
    kSLSDeviceDictionariesKey = "SLDeviceDictionaries";
    kSLSGestureScrollDeviceTypeKey = "SLGestureScrollDeviceType";
    kSLSGestureScrollDevicesKey = "SLGestureScrollDeviceIDs";
    kSLSMouseDevicesKey = "SLMouseDeviceIDs";
    kSLSScreenTimeSuppressAnimationDurationKey = "animationDuration";
    kSLSTrackpadDevicesKey = "SLTrackpadDeviceIDs";
    kSLWindowInnerRimDensity = "com.apple.WindowShadowInnerRimDensity";
    kSLWindowInnerRimRadius = "com.apple.WindowShadowInnerRimRadius";
    kSLWindowInnerRimStyleWhite = "com.apple.WindowShadowInnerRimStyleWhite";
    kSLWindowRimRadius = "com.apple.WindowShadowRimRadius";
    kSLWindowRimStyleWhite = "com.apple.WindowShadowRimStyleWhite";

    SLSWindowQueryKeyExcludeProcess;
    SLSWindowQueryKeyExcludeTags;
    SLSWindowQueryKeyIncludeTags;
    SLSWindowQueryKeyOwner;
    SLSWindowQueryKeySpaceListOptions;
    SLSWindowQueryKeySpaces;
    SLSWindowQueryKeyWorkspaceWindowListOptions;
    SLWindowContextShouldUseCA;
    kSLMenuBarIsRevealedKey;
    kSLMenuBarRevealDurationKey;
    kSLSCoordinatedSystemStatusBarMetricsChangedNotificationName;
    kSLSMenuBarHasHiddenUserspaceBarKey;
    kSLSMenuBarIncreasedContrast;
    kSLSMenuBarReduceTransparency;
    kSLSScreenTimeSuppressStateKey;
}
