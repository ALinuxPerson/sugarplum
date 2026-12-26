//! The display system state `GetDisplaySystemState` returns: every display with its identity, geometry and modes.
//!
//! It is an archive of SkyLight's `CGSDisplaySystemState`, written field by field, little-endian and without alignment.
//! The layout is from the reader in SkyLight and the writer in CoreDisplay (20G1443), and the 2534 bytes the Big Sur
//! reference VM answered decode with it to the last byte and encode back to the same bytes:
//!
//! ```text
//! state   = header (0x24 bytes, the display count last), then the displays
//! display = fields (0xdc bytes, the mode count last), the modes, i32 index of the current mode
//! mode    = fields (0x38 bytes), the pixel encoding and a NUL, 4 u32, u8
//! ```
//!
//! A display and a mode start with a flag that says whether link descriptions follow them. No sample has one, so a state
//! that does is refused ([`DisplayStateError::Links`]) and none is ever written.
//!
//! Fields named `unknown_` and their offset are not understood. What the server puts in a state is not decided here but in
//! the `skylight::session::display_state` module of `sugarplum-windowserver-base`.

mod raw;

use std::ffi::CString;

use bitflags::bitflags;
use sugarplum_models::{
    ColorSpaceId, Desktop, DesktopSize, DisplayChangedSeed, DisplayId, DisplayUuid, Pixel,
    PixelSize, Stride,
};
use sugarplum_skylight_protocol_base::wire;

/// Why bytes are not a display system state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DisplayStateError {
    /// The bytes end before the state does.
    #[error("the display state is truncated")]
    Truncated,
    /// A display or a mode has link descriptions, whose use is not known.
    #[error("the display state has link descriptions")]
    Links,
    /// A byte that is a boolean is neither 0 nor 1.
    #[error("{0} is not a boolean")]
    NotBoolean(u8),
    /// Bytes are left after the last display.
    #[error("{0} bytes follow the display state")]
    TrailingBytes(usize),
}

/// The seed of a display system state: a client sends back the one it has cached, and 0 when it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, derive_more::Display)]
pub struct DisplayStateSeed(pub u64);

wire!(newtype u64: DisplayStateSeed);

/// The seed of the mapping of displays (1 in the recording). What changes it is not known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayMappingSeed(pub u32);

/// The seeds that change with the display configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplaySeeds {
    /// The whole state's.
    pub state: DisplayStateSeed,
    /// The one that requests such as `MoveWindowOnMatchingDisplayChangedSeed` carry.
    pub changed: DisplayChangedSeed,
}

/// Where the display configuration came from. The names are SkyLight's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, num_enum::FromPrimitive, num_enum::IntoPrimitive)]
#[repr(u32)]
pub enum ConfigurationOrigin {
    /// Not set.
    Unset = 0,
    /// The hardware's default, as in the recording.
    HardwareDefault = 1,
    /// The user's saved preferences.
    SavedPreferences = 2,
    /// SkyLight's own "unknown".
    Unknown = 3,
    /// An application asked for it.
    Application = 4,
    /// Any other number, as sent.
    #[num_enum(catch_all)]
    Other(u32),
}

/// The state of all displays.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplaySystemState {
    /// Not understood: 0 in the recording.
    pub unknown_00: u32,
    /// The seeds a client compares.
    pub seeds: DisplaySeeds,
    /// The mapping's seed.
    pub mapping_seed: DisplayMappingSeed,
    /// Not understood: 0 in the recording. The client keeps only whether it is 0.
    pub unknown_14: u32,
    /// Not understood: 0 in the recording.
    pub unknown_18: u32,
    /// Where the configuration came from.
    pub origin: ConfigurationOrigin,
    /// The displays. The recording has the VM's screen and four offline spares of one point each.
    pub displays: Vec<DisplayRecord>,
}

/// The number of a display's unit in the server, which Apple also calls its device alias: 0 for the main display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayUnit(pub u32);

wire!(newtype Field: DisplayUnit);

/// A display's bit in OpenGL's display masks (`CGOpenGLDisplayMask`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpenGlDisplayMask(pub u32);

impl OpenGlDisplayMask {
    /// The mask of one unit. A unit past the 32 that have a bit has none.
    #[must_use]
    pub const fn of(unit: DisplayUnit) -> Self {
        Self(match 1u32.checked_shl(unit.0) {
            Some(mask) => mask,
            None => 0,
        })
    }
}

/// A display's vendor (`CGDisplayVendorNumber`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VendorNumber(pub u32);

/// A display's model (`CGDisplayModelNumber`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelNumber(pub u32);

/// A display's serial number (`CGDisplaySerialNumber`), 0 for none.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplaySerialNumber(pub u32);

/// A rectangle of the desktop as the display state has it, in doubles.
pub type DisplayRect = euclid::Rect<f64, Desktop>;

bitflags! {
    /// A display's 20 booleans: the bit's number is the boolean's place, the first being at offset 0xbc of the display. The
    /// `QUERY_` names are the numbers of SkyLight's own status queries, and `UNKNOWN_` ones have the offset.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct DisplayFlags: u32 {
        /// OpenGL is accelerated.
        const OPENGL_ACCELERATION = 1 << 0;
        /// The display sleeps.
        const ASLEEP = 1 << 1;
        /// Status query 4, not understood: set on the recorded screen only.
        const QUERY_4 = 1 << 2;
        /// The display is built in.
        const BUILTIN = 1 << 3;
        /// The client reports [`DisplayRecord::alternate_bounds`] and not [`DisplayRecord::bounds`].
        const USES_ALTERNATE_BOUNDS = 1 << 4;
        /// The display does not dim.
        const DOES_NOT_DIM = 1 << 5;
        /// One of the conditions of [`DisplayRecord::is_active`]; set on all recorded displays.
        const CAN_BE_ACTIVE = 1 << 6;
        /// The display is always in a mirror set.
        const ALWAYS_IN_MIRROR_SET = 1 << 7;
        /// Status query 30, not understood: set on the recorded spares only.
        const QUERY_30 = 1 << 8;
        /// Status query 8, not understood: a display that has it is not active.
        const QUERY_8 = 1 << 9;
        /// Not understood: set on the recorded screen only.
        const UNKNOWN_C6 = 1 << 10;
        /// The display is in a hardware mirror set.
        const IN_HARDWARE_MIRROR_SET = 1 << 11;
        /// The display is in a mirror set.
        const IN_MIRROR_SET = 1 << 12;
        /// The main display.
        const MAIN = 1 << 13;
        /// The display is online.
        const ONLINE = 1 << 14;
        /// Status query 28, not understood.
        const QUERY_28 = 1 << 15;
        /// Not understood: set on all recorded displays.
        const UNKNOWN_CC = 1 << 16;
        /// The display is stereo.
        const STEREO = 1 << 17;
        /// Status query 27, not understood.
        const QUERY_27 = 1 << 18;
        /// Status query 29, not understood.
        const QUERY_29 = 1 << 19;
    }
}

/// One display.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayRecord {
    /// Its id.
    pub id: DisplayId,
    /// The display it mirrors, 0 for none.
    pub mirror_parent: DisplayId,
    /// The master of its hardware mirror set, 0 for none.
    pub hardware_mirror_master: DisplayId,
    /// Its unit.
    pub unit: DisplayUnit,
    /// Its bit in OpenGL's masks.
    pub opengl_mask: OpenGlDisplayMask,
    /// The unit it is an alias of. While it is [`Self::unit`] the client uses [`Self::id`] as it is, and else the id with
    /// its low 31 bits inverted.
    pub primary_unit: DisplayUnit,
    /// Not understood: 0 in the recording.
    pub unknown_1c: u32,
    /// Not understood: 0 on the recorded screen and 0x33 on the spares.
    pub unknown_20: u32,
    /// The rotation, as sent: 0 in the recording, which does not tell its unit.
    pub rotation: u32,
    /// The color space of the display's profile. This is inferred: the recorded screen has the id whose `CopyColorSpace`
    /// reply was an ICC profile, and the spares have 0.
    pub color_space: ColorSpaceId,
    /// Not understood: 1 in the recording.
    pub unknown_2c: u32,
    /// Its vendor.
    pub vendor: VendorNumber,
    /// Its model.
    pub model: ModelNumber,
    /// Its serial number.
    pub serial: DisplaySerialNumber,
    /// Its UUID, all ones in the recording.
    pub uuid: DisplayUuid,
    /// Its place on the desktop, which `SLSGetDisplayBounds` returns.
    pub bounds: DisplayRect,
    /// What is returned instead with [`DisplayFlags::USES_ALTERNATE_BOUNDS`]. The same as [`Self::bounds`] in the recording.
    pub alternate_bounds: DisplayRect,
    /// A third rectangle, not understood. The same as [`Self::bounds`] in the recording.
    pub unknown_8c: DisplayRect,
    /// A size, not understood: 0 by 0 in the recording.
    pub unknown_ac: euclid::default::Size2D<f64>,
    /// Its booleans.
    pub flags: DisplayFlags,
    /// Not understood: 0 in the recording.
    pub unknown_d0: u32,
    /// Not understood: 0 in the recording.
    pub unknown_d4: u32,
    /// Its modes.
    pub modes: Vec<DisplayMode>,
    /// The index of the current mode in [`Self::modes`], as sent.
    pub current_mode: i32,
}

/// The number of a mode of a display (`CGSDisplayMode`'s).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeNumber(pub u32);

/// IOKit's id of a mode (`IODisplayModeID`): the mode's number and one on the recorded screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IoModeId(pub u32);

bitflags! {
    /// IOKit's flags of a mode (`kDisplayMode...Flag` of `IOGraphicsTypes.h`), those the recorded modes have. The recording
    /// also has bits that the header does not name, which are kept.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct IoModeFlags: u32 {
        /// `kDisplayModeValidFlag`.
        const VALID = 0x1;
        /// `kDisplayModeSafeFlag`.
        const SAFE = 0x2;
        /// `kDisplayModeDefaultFlag`.
        const DEFAULT = 0x4;
        /// `kDisplayModeAlwaysShowFlag`.
        const ALWAYS_SHOW = 0x8;
        /// `kDisplayModeBuiltInFlag`.
        const BUILT_IN = 0x400;
        /// `kDisplayModeNativeFlag`.
        const NATIVE = 0x0200_0000;
    }
}

/// A mode's refresh rate in hertz, which need not be whole.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeRefreshRate(pub f32);

/// How dense a mode's pixels are, in dots per inch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DotsPerInch {
    /// Across.
    pub horizontal: u32,
    /// Down.
    pub vertical: u32,
}

/// The code of a mode's pixel depth, not a number of bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelDepth(pub u32);

impl PixelDepth {
    /// 32-bit pixels, as in every recorded mode.
    pub const BITS_32: Self = Self(4);
}

/// How a mode stores a pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PixelLayout {
    /// The channel of each bit, highest first, as `IOPixelEncoding` writes it.
    pub encoding: CString,
    /// The code of its depth.
    pub depth: PixelDepth,
    /// The bits of a pixel.
    pub bits_per_pixel: u32,
    /// The bits of a channel.
    pub bits_per_sample: u32,
    /// The channels of a pixel.
    pub samples_per_pixel: u32,
}

impl PixelLayout {
    /// 32-bit pixels of eight bits each of red, green and blue, as in every recorded mode.
    #[must_use]
    pub fn rgb_32() -> Self {
        Self {
            encoding: c"--------RRRRRRRRGGGGGGGGBBBBBBBB".to_owned(),
            depth: PixelDepth::BITS_32,
            bits_per_pixel: 32,
            bits_per_sample: 8,
            samples_per_pixel: 3,
        }
    }
}

/// One mode of a display.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayMode {
    /// Its number.
    pub number: ModeNumber,
    /// IOKit's id for it.
    pub io_mode: IoModeId,
    /// Its flags.
    pub flags: IoModeFlags,
    /// A second set of flags. How it differs from the first is not known: the recorded modes have
    /// [`IoModeFlags::SAFE`] in this one and, except the native mode, not in the other.
    pub io_flags: IoModeFlags,
    /// Its refresh rate.
    pub refresh: ModeRefreshRate,
    /// Its size in pixels.
    pub pixel_size: PixelSize,
    /// Its size in points.
    pub size: DesktopSize,
    /// The length of a row of pixels.
    pub stride: Stride,
    /// Its dots per inch.
    pub dpi: DotsPerInch,
    /// Its pixels per point.
    pub density: euclid::Scale<f32, Desktop, Pixel>,
    /// How it stores a pixel.
    pub pixels: PixelLayout,
    /// The display has no valid mode, and this one stands in for it.
    pub invalid: bool,
}

impl DisplayRecord {
    /// Whether the display is active, by the client's rule.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.flags
            .contains(DisplayFlags::ONLINE.union(DisplayFlags::CAN_BE_ACTIVE))
            && !self
                .flags
                .intersects(DisplayFlags::QUERY_8.union(DisplayFlags::ASLEEP))
    }

    /// The current mode, or `None` if [`Self::current_mode`] names none.
    #[must_use]
    pub fn mode(&self) -> Option<&DisplayMode> {
        self.modes.get(usize::try_from(self.current_mode).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What the reference VM answered: identical in all 23 recorded replies whose region the dump kept.
    const RECORDED: &[u8] = include_bytes!("../recorded/display-system-state.bin");

    fn rect(x: f64, y: f64, width: f64, height: f64) -> DisplayRect {
        DisplayRect::new(euclid::point2(x, y), euclid::size2(width, height))
    }

    const SEEDS: DisplaySeeds = DisplaySeeds {
        state: DisplayStateSeed(0x1_0000_0009),
        changed: DisplayChangedSeed(5),
    };

    #[test]
    fn the_recorded_state_decodes_and_encodes_back() {
        let state = DisplaySystemState::decode(RECORDED).unwrap();
        assert_eq!(state.encode(), RECORDED);
        assert_eq!(state.seeds.state, DisplayStateSeed(8));
        assert_eq!(state.seeds.changed, DisplayChangedSeed(4));
        assert_eq!(state.mapping_seed, DisplayMappingSeed(1));
        assert_eq!(state.origin, ConfigurationOrigin::HardwareDefault);
        let [screen, spares @ ..] = &state.displays[..] else {
            panic!("no display");
        };
        let ids: Vec<_> = spares.iter().map(|spare| spare.id.0).collect();
        assert_eq!(ids, [0x3f_003d, 0x3f_003e, 0x3f_003f, 0x3f_0040]);
        assert!(screen.is_active() && !spares.iter().any(DisplayRecord::is_active));
        assert_eq!(screen.modes.len(), 9);
        assert_eq!(screen.current_mode, 8);
        assert_eq!(
            screen.mode(),
            Some(&DisplayMode {
                number: ModeNumber(8),
                io_mode: IoModeId(9),
                flags: IoModeFlags::from_bits_retain(0x0200_0409),
                io_flags: IoModeFlags::from_bits_retain(0x0200_040b),
                refresh: ModeRefreshRate(75.0),
                pixel_size: PixelSize::new(1280, 800),
                size: DesktopSize::new(1280, 800),
                stride: Stride(5120),
                dpi: DotsPerInch {
                    horizontal: 72,
                    vertical: 72
                },
                density: euclid::Scale::new(1.0),
                pixels: PixelLayout::rgb_32(),
                invalid: false,
            })
        );
        // The VM's native mode.
        let native = IoModeFlags::from_bits_retain(0x0200_040f);
        assert_eq!(
            (screen.modes[7].flags, screen.modes[7].io_flags),
            (native, native)
        );
    }

    #[test]
    fn every_field_has_its_own_place() {
        let mode = DisplayMode {
            number: ModeNumber(1),
            io_mode: IoModeId(2),
            flags: IoModeFlags::from_bits_retain(3),
            io_flags: IoModeFlags::from_bits_retain(4),
            refresh: ModeRefreshRate(59.94),
            pixel_size: PixelSize::new(5, 6),
            size: DesktopSize::new(7, 8),
            stride: Stride(9),
            dpi: DotsPerInch {
                horizontal: 10,
                vertical: 11,
            },
            density: euclid::Scale::new(1.5),
            pixels: PixelLayout {
                encoding: c"RGB".to_owned(),
                depth: PixelDepth(12),
                bits_per_pixel: 13,
                bits_per_sample: 14,
                samples_per_pixel: 15,
            },
            invalid: true,
        };
        let state = DisplaySystemState {
            unknown_00: 1,
            seeds: SEEDS,
            mapping_seed: DisplayMappingSeed(2),
            unknown_14: 3,
            unknown_18: 4,
            origin: ConfigurationOrigin::Other(77),
            displays: vec![DisplayRecord {
                id: DisplayId(1),
                mirror_parent: DisplayId(2),
                hardware_mirror_master: DisplayId(3),
                unit: DisplayUnit(4),
                opengl_mask: OpenGlDisplayMask(5),
                primary_unit: DisplayUnit(6),
                unknown_1c: 7,
                unknown_20: 8,
                rotation: 9,
                color_space: ColorSpaceId(10),
                unknown_2c: 11,
                vendor: VendorNumber(12),
                model: ModelNumber(13),
                serial: DisplaySerialNumber(14),
                uuid: DisplayUuid::from_bytes(std::array::from_fn(|at| at as u8)),
                bounds: rect(1.0, 2.0, 3.0, 4.0),
                alternate_bounds: rect(5.0, 6.0, 7.0, 8.0),
                unknown_8c: rect(9.0, 10.0, 11.0, 12.0),
                unknown_ac: euclid::size2(13.0, 14.0),
                flags: DisplayFlags::OPENGL_ACCELERATION | DisplayFlags::QUERY_29,
                unknown_d0: 15,
                unknown_d4: 16,
                modes: vec![mode],
                current_mode: -1,
            }],
        };
        let bytes = state.encode();
        assert_eq!((bytes[0x24 + 0xbc], bytes[0x24 + 0xcf]), (1, 1));
        assert_eq!(bytes[0x24 + 0xbd..0x24 + 0xcf], [0; 18]);
        let decoded = DisplaySystemState::decode(&bytes).unwrap();
        assert_eq!(decoded, state);
        assert_eq!(decoded.displays[0].mode(), None);
    }

    #[test]
    fn a_state_that_is_cut_short_or_malformed_is_refused() {
        for length in 0..RECORDED.len() {
            assert_eq!(
                DisplaySystemState::decode(&RECORDED[..length]),
                Err(DisplayStateError::Truncated),
                "{length} bytes"
            );
        }
        let with = |at: usize, value: u8| {
            let mut bytes = RECORDED.to_vec();
            bytes[at] = value;
            DisplaySystemState::decode(&bytes)
        };
        // The link flags of the first display and of its first mode, and the display's first boolean.
        assert_eq!(with(0x24, 1), Err(DisplayStateError::Links));
        assert_eq!(with(0x24 + 0xdc, 1), Err(DisplayStateError::Links));
        assert_eq!(with(0x24 + 0xbc, 2), Err(DisplayStateError::NotBoolean(2)));
        // More displays, or modes, than there are bytes for.
        assert_eq!(with(0x23, 0xff), Err(DisplayStateError::Truncated));
        assert!(with(0x24 + 0xdb, 0xff).is_err());
        assert_eq!(
            DisplaySystemState::decode(&[RECORDED, &[0]].concat()),
            Err(DisplayStateError::TrailingBytes(1))
        );
    }
}
