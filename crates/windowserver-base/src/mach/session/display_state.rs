//! What the server tells Mach clients about the session's display: the seeds of its configuration, and the display system
//! state that describes it.
//!
//! The format of the state is [`sugarplum_skylight_protocol::session::display_state`]. What is chosen here is what goes in it:
//! one display with one mode, which have the identity, the flags and the values that nobody understands of the Big Sur reference VM's
//! screen, and the size, scale and refresh rate of the session.

use sugarplum_models::{
    ColorSpaceId, DisplayChangedSeed, DisplayConfig, DisplayId, DisplayUuid, Stride,
};
use sugarplum_skylight_protocol::session::display_state::{
    ConfigurationOrigin, DisplayFlags, DisplayMappingSeed, DisplayMode, DisplayRecord, DisplayRect,
    DisplaySeeds, DisplaySerialNumber, DisplayStateSeed, DisplaySystemState, DisplayUnit,
    DotsPerInch, IoModeFlags, IoModeId, ModeNumber, ModeRefreshRate, ModelNumber,
    OpenGlDisplayMask, PixelLayout, VendorNumber,
};

/// The id of the main display, which is the reference VM's.
const MAIN_DISPLAY: DisplayId = DisplayId(0x5b81_c5c0);

/// What the reference VM's screen has.
const SCREEN_FLAGS: DisplayFlags = DisplayFlags::QUERY_4
    .union(DisplayFlags::BUILTIN)
    .union(DisplayFlags::CAN_BE_ACTIVE)
    .union(DisplayFlags::UNKNOWN_C6)
    .union(DisplayFlags::MAIN)
    .union(DisplayFlags::ONLINE)
    .union(DisplayFlags::UNKNOWN_CC);

/// Both sets of flags of the reference VM's native mode, `0x200040f`.
const NATIVE_MODE_FLAGS: IoModeFlags = IoModeFlags::VALID
    .union(IoModeFlags::SAFE)
    .union(IoModeFlags::DEFAULT)
    .union(IoModeFlags::ALWAYS_SHOW)
    .union(IoModeFlags::BUILT_IN)
    .union(IoModeFlags::NATIVE);

/// The dots in an inch with one pixel to a point, as a point is 1/72 inch.
const DPI_AT_1X: u32 = 72;

/// The display configuration Mach clients were last told of, and its seeds. Requests that carry a seed are compared
/// against these, so everything that needs one asks [`DisplayDescription::seeds`].
pub(crate) struct DisplayDescription {
    config: DisplayConfig,
    seeds: DisplaySeeds,
}

impl DisplayDescription {
    /// The first configuration of a session, with the seeds the Big Sur reference VM had.
    pub(crate) const fn new(config: DisplayConfig) -> Self {
        Self {
            config,
            seeds: DisplaySeeds {
                state: DisplayStateSeed(8),
                changed: DisplayChangedSeed(4),
            },
        }
    }

    /// The seeds of `config`, the current configuration: new ones if it is not the one last described. No session changes
    /// its configuration yet.
    pub(crate) fn seeds(&mut self, config: DisplayConfig) -> DisplaySeeds {
        if config != self.config {
            self.config = config;
            self.seeds = DisplaySeeds {
                state: DisplayStateSeed(self.seeds.state.0.wrapping_add(1)),
                changed: DisplayChangedSeed(self.seeds.changed.0.wrapping_add(1)),
            };
        }
        self.seeds
    }
}

/// The state of a session with the one display `config` describes, in the only mode it has.
pub(crate) fn system_state(config: DisplayConfig, seeds: DisplaySeeds) -> DisplaySystemState {
    fn main_display(config: DisplayConfig) -> DisplayRecord {
        let unit = DisplayUnit(0);
        let bounds = DisplayRect::from_size(config.size.to_f64());
        DisplayRecord {
            id: MAIN_DISPLAY,
            mirror_parent: DisplayId(0),
            hardware_mirror_master: DisplayId(0),
            unit,
            opengl_mask: OpenGlDisplayMask::of(unit),
            primary_unit: unit,
            unknown_1c: 0,
            unknown_20: 0,
            rotation: 0,
            color_space: ColorSpaceId(0x7ba0_6ee3),
            unknown_2c: 1,
            vendor: VendorNumber(0x756e_6b6e),
            model: ModelNumber(0x717),
            serial: DisplaySerialNumber(0),
            uuid: DisplayUuid::MAIN,
            bounds,
            alternate_bounds: bounds,
            unknown_8c: bounds,
            unknown_ac: euclid::default::Size2D::zero(),
            flags: SCREEN_FLAGS,
            unknown_d0: 0,
            unknown_d4: 0,
            modes: vec![native_mode(config)],
            current_mode: 0,
        }
    }

    fn native_mode(config: DisplayConfig) -> DisplayMode {
        let pixel_size = config.pixel_size();
        let dpi = DPI_AT_1X.saturating_mul(config.scale_factor());
        DisplayMode {
            number: ModeNumber(0),
            io_mode: IoModeId(1),
            flags: NATIVE_MODE_FLAGS,
            io_flags: NATIVE_MODE_FLAGS,
            refresh: ModeRefreshRate(config.refresh.0 as f32),
            pixel_size,
            size: config.size,
            stride: Stride::packed(pixel_size.width),
            dpi: DotsPerInch {
                horizontal: dpi,
                vertical: dpi,
            },
            density: euclid::Scale::new(config.scale_factor() as f32),
            pixels: PixelLayout::rgb_32(),
            invalid: false,
        }
    }

    DisplaySystemState {
        unknown_00: 0,
        seeds,
        mapping_seed: DisplayMappingSeed(1),
        unknown_14: 0,
        unknown_18: 0,
        origin: ConfigurationOrigin::HardwareDefault,
        displays: vec![main_display(config)],
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{DesktopSize, DisplayScale, PixelSize, RefreshRate};

    use super::*;

    /// What the reference VM answered: identical in all 23 recorded replies whose region the dump kept.
    const RECORDED: &[u8] =
        include_bytes!("../../../../skylight-protocol/src/recorded/display-system-state.bin");

    fn config(scale: u32) -> DisplayConfig {
        DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(scale),
        }
    }

    const SEEDS: DisplaySeeds = DisplaySeeds {
        state: DisplayStateSeed(0x1_0000_0009),
        changed: DisplayChangedSeed(5),
    };

    #[test]
    fn a_generated_display_is_the_recorded_screen_but_for_its_modes() {
        let recorded = DisplaySystemState::decode(RECORDED).unwrap();
        let ours = system_state(config(1), recorded.seeds);
        assert_eq!(
            ours,
            DisplaySystemState {
                displays: vec![DisplayRecord {
                    modes: ours.displays[0].modes.clone(),
                    current_mode: 0,
                    ..recorded.displays[0].clone()
                }],
                ..recorded.clone()
            }
        );
        // The VM's mode 7 is its native one.
        let native = &recorded.displays[0].modes[7];
        let mode = &ours.displays[0].modes[0];
        assert_eq!((mode.flags, mode.io_flags), (native.flags, native.io_flags));
    }

    #[test]
    fn a_generated_state_describes_the_one_display_at_each_scale() {
        for (scale, pixel_size, stride, dpi, density) in [
            (1, PixelSize::new(1280, 800), 5120, 72, 1.0),
            (2, PixelSize::new(2560, 1600), 10240, 144, 2.0),
        ] {
            let bytes = system_state(config(scale), SEEDS).encode();
            assert_eq!(bytes[4..12], 0x1_0000_0009_u64.to_le_bytes());
            assert_eq!(bytes[12..16], 5u32.to_le_bytes());
            let state = DisplaySystemState::decode(&bytes).unwrap();
            assert_eq!(state.seeds, SEEDS);
            let [display] = &state.displays[..] else {
                panic!("{} displays", state.displays.len());
            };
            assert_eq!(display.id, MAIN_DISPLAY);
            assert!(
                display
                    .flags
                    .contains(DisplayFlags::MAIN | DisplayFlags::ONLINE)
            );
            assert!(display.is_active());
            // The bounds are in points, whatever the scale.
            let bounds = DisplayRect::from_size(euclid::size2(1280.0, 800.0));
            assert_eq!(
                [display.bounds, display.alternate_bounds, display.unknown_8c],
                [bounds; 3]
            );
            assert_eq!(display.modes.len(), 1);
            assert_eq!(
                display.mode(),
                Some(&DisplayMode {
                    number: ModeNumber(0),
                    io_mode: IoModeId(1),
                    flags: IoModeFlags::from_bits_retain(0x0200_040f),
                    io_flags: IoModeFlags::from_bits_retain(0x0200_040f),
                    refresh: ModeRefreshRate(60.0),
                    pixel_size,
                    size: DesktopSize::new(1280, 800),
                    stride: Stride(stride),
                    dpi: DotsPerInch {
                        horizontal: dpi,
                        vertical: dpi
                    },
                    density: euclid::Scale::new(density),
                    pixels: PixelLayout::rgb_32(),
                    invalid: false,
                })
            );
        }
    }
}
