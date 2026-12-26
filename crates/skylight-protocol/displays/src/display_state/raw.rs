//! The fields of a display system state as they are laid out, and how the state is encoded and decoded.

use std::ffi::CStr;

use euclid::{point2, size2};
use sugarplum_models::{
    ColorSpaceId, DesktopSize, DisplayChangedSeed, DisplayId, DisplayUuid, PixelSize, Stride,
};
use zerocopy::little_endian::{F32, F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{
    ConfigurationOrigin, DisplayFlags, DisplayMappingSeed, DisplayMode, DisplayRecord, DisplayRect,
    DisplaySeeds, DisplaySerialNumber, DisplayStateError, DisplayStateSeed, DisplaySystemState,
    DisplayUnit, DotsPerInch, IoModeFlags, IoModeId, ModeNumber, ModeRefreshRate, ModelNumber,
    OpenGlDisplayMask, PixelDepth, PixelLayout, VendorNumber,
};

/// The link flag of a display or a mode that no link descriptions follow.
const NO_LINKS: u32 = 0;

/// The start of the state. The displays follow.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct StateHeader {
    unknown_00: U32,
    seed: U64,
    changed_seed: U32,
    mapping_seed: U32,
    unknown_14: U32,
    unknown_18: U32,
    origin: U32,
    display_count: U32,
}
const _: () = assert!(size_of::<StateHeader>() == 0x24);

/// The start of a display. Its modes follow, and then the index of the current one.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DisplayFields {
    links: U32,
    id: U32,
    mirror_parent: U32,
    hardware_mirror_master: U32,
    unit: U32,
    opengl_mask: U32,
    primary_unit: U32,
    unknown_1c: U32,
    unknown_20: U32,
    rotation: U32,
    color_space: U32,
    unknown_2c: U32,
    vendor: U32,
    model: U32,
    serial: U32,
    uuid: [u8; 16],
    bounds: [F64; 4],
    alternate_bounds: [F64; 4],
    unknown_8c: [F64; 4],
    unknown_ac: [F64; 2],
    flags: [u8; 20],
    unknown_d0: U32,
    unknown_d4: U32,
    mode_count: U32,
}
const _: () = assert!(size_of::<DisplayFields>() == 0xdc);
const _: () = assert!(std::mem::offset_of!(DisplayFields, flags) == 0xbc);

/// The start of a mode. The pixel encoding with its NUL follows, and then a [`ModeTail`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ModeFields {
    links: U32,
    number: U32,
    io_mode: U32,
    flags: U32,
    io_flags: U32,
    refresh: F32,
    pixel_width: U32,
    pixel_height: U32,
    width: U32,
    height: U32,
    row_bytes: U32,
    horizontal_dpi: U32,
    vertical_dpi: U32,
    density: F32,
}
const _: () = assert!(size_of::<ModeFields>() == 0x38);

/// The end of a mode.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct ModeTail {
    depth: U32,
    bits_per_pixel: U32,
    bits_per_sample: U32,
    samples_per_pixel: U32,
    invalid: u8,
}
const _: () = assert!(size_of::<ModeTail>() == 17);

/// Take a value off the front of `bytes`.
fn take<T: FromBytes>(bytes: &mut &[u8]) -> Result<T, DisplayStateError> {
    let (value, rest) = T::read_from_prefix(bytes).map_err(|_| DisplayStateError::Truncated)?;
    *bytes = rest;
    Ok(value)
}

const fn boolean(byte: u8) -> Result<bool, DisplayStateError> {
    match byte {
        0 => Ok(false),
        1 => Ok(true),
        other => Err(DisplayStateError::NotBoolean(other)),
    }
}

const fn refuse_links(links: U32) -> Result<(), DisplayStateError> {
    match links.get() {
        NO_LINKS => Ok(()),
        _ => Err(DisplayStateError::Links),
    }
}

fn rect_to_wire(rect: DisplayRect) -> [F64; 4] {
    [
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    ]
    .map(F64::new)
}

fn rect_from_wire(rect: [F64; 4]) -> DisplayRect {
    let [x, y, width, height] = rect.map(F64::get);
    DisplayRect::new(point2(x, y), size2(width, height))
}

impl DisplayFlags {
    fn to_wire(self) -> [u8; 20] {
        std::array::from_fn(|place| u8::from(self.bits() >> place & 1 != 0))
    }

    fn from_wire(bytes: [u8; 20]) -> Result<Self, DisplayStateError> {
        let mut bits = 0;
        for (place, byte) in bytes.into_iter().enumerate() {
            bits |= u32::from(boolean(byte)?) << place;
        }
        Ok(Self::from_bits_retain(bits))
    }
}

impl DisplaySystemState {
    /// The state as `GetDisplaySystemState` returns it.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        let header = StateHeader {
            unknown_00: self.unknown_00.into(),
            seed: self.seeds.state.0.into(),
            changed_seed: self.seeds.changed.0.into(),
            mapping_seed: self.mapping_seed.0.into(),
            unknown_14: self.unknown_14.into(),
            unknown_18: self.unknown_18.into(),
            origin: u32::from(self.origin).into(),
            display_count: (self.displays.len() as u32).into(),
        };
        let mut bytes = header.as_bytes().to_vec();
        for display in &self.displays {
            display.encode(&mut bytes);
        }
        bytes
    }

    /// Read a serialized state.
    ///
    /// # Errors
    ///
    /// Returns [`DisplayStateError`] if the bytes are not exactly one state without link descriptions.
    pub fn decode(mut bytes: &[u8]) -> Result<Self, DisplayStateError> {
        let header: StateHeader = take(&mut bytes)?;
        let displays = (0..header.display_count.get())
            .map(|_| DisplayRecord::decode(&mut bytes))
            .collect::<Result<_, _>>()?;
        if !bytes.is_empty() {
            return Err(DisplayStateError::TrailingBytes(bytes.len()));
        }
        Ok(Self {
            unknown_00: header.unknown_00.get(),
            seeds: DisplaySeeds {
                state: DisplayStateSeed(header.seed.get()),
                changed: DisplayChangedSeed(header.changed_seed.get()),
            },
            mapping_seed: DisplayMappingSeed(header.mapping_seed.get()),
            unknown_14: header.unknown_14.get(),
            unknown_18: header.unknown_18.get(),
            origin: ConfigurationOrigin::from(header.origin.get()),
            displays,
        })
    }
}

impl DisplayRecord {
    fn encode(&self, bytes: &mut Vec<u8>) {
        let fields = DisplayFields {
            links: NO_LINKS.into(),
            id: self.id.0.into(),
            mirror_parent: self.mirror_parent.0.into(),
            hardware_mirror_master: self.hardware_mirror_master.0.into(),
            unit: self.unit.0.into(),
            opengl_mask: self.opengl_mask.0.into(),
            primary_unit: self.primary_unit.0.into(),
            unknown_1c: self.unknown_1c.into(),
            unknown_20: self.unknown_20.into(),
            rotation: self.rotation.into(),
            color_space: self.color_space.0.into(),
            unknown_2c: self.unknown_2c.into(),
            vendor: self.vendor.0.into(),
            model: self.model.0.into(),
            serial: self.serial.0.into(),
            uuid: self.uuid.into_bytes(),
            bounds: rect_to_wire(self.bounds),
            alternate_bounds: rect_to_wire(self.alternate_bounds),
            unknown_8c: rect_to_wire(self.unknown_8c),
            unknown_ac: [self.unknown_ac.width, self.unknown_ac.height].map(F64::new),
            flags: self.flags.to_wire(),
            unknown_d0: self.unknown_d0.into(),
            unknown_d4: self.unknown_d4.into(),
            mode_count: (self.modes.len() as u32).into(),
        };
        bytes.extend_from_slice(fields.as_bytes());
        for mode in &self.modes {
            mode.encode(bytes);
        }
        bytes.extend_from_slice(I32::new(self.current_mode).as_bytes());
    }

    fn decode(bytes: &mut &[u8]) -> Result<Self, DisplayStateError> {
        let fields: DisplayFields = take(bytes)?;
        refuse_links(fields.links)?;
        let flags = DisplayFlags::from_wire(fields.flags)?;
        let modes = (0..fields.mode_count.get())
            .map(|_| DisplayMode::decode(bytes))
            .collect::<Result<_, _>>()?;
        let current_mode = take::<I32>(bytes)?.get();
        Ok(Self {
            id: DisplayId(fields.id.get()),
            mirror_parent: DisplayId(fields.mirror_parent.get()),
            hardware_mirror_master: DisplayId(fields.hardware_mirror_master.get()),
            unit: DisplayUnit(fields.unit.get()),
            opengl_mask: OpenGlDisplayMask(fields.opengl_mask.get()),
            primary_unit: DisplayUnit(fields.primary_unit.get()),
            unknown_1c: fields.unknown_1c.get(),
            unknown_20: fields.unknown_20.get(),
            rotation: fields.rotation.get(),
            color_space: ColorSpaceId(fields.color_space.get()),
            unknown_2c: fields.unknown_2c.get(),
            vendor: VendorNumber(fields.vendor.get()),
            model: ModelNumber(fields.model.get()),
            serial: DisplaySerialNumber(fields.serial.get()),
            uuid: DisplayUuid::from_bytes(fields.uuid),
            bounds: rect_from_wire(fields.bounds),
            alternate_bounds: rect_from_wire(fields.alternate_bounds),
            unknown_8c: rect_from_wire(fields.unknown_8c),
            unknown_ac: fields.unknown_ac.map(F64::get).into(),
            flags,
            unknown_d0: fields.unknown_d0.get(),
            unknown_d4: fields.unknown_d4.get(),
            modes,
            current_mode,
        })
    }
}

impl DisplayMode {
    fn encode(&self, bytes: &mut Vec<u8>) {
        let fields = ModeFields {
            links: NO_LINKS.into(),
            number: self.number.0.into(),
            io_mode: self.io_mode.0.into(),
            flags: self.flags.bits().into(),
            io_flags: self.io_flags.bits().into(),
            refresh: self.refresh.0.into(),
            pixel_width: self.pixel_size.width.into(),
            pixel_height: self.pixel_size.height.into(),
            width: self.size.width.into(),
            height: self.size.height.into(),
            row_bytes: self.stride.0.into(),
            horizontal_dpi: self.dpi.horizontal.into(),
            vertical_dpi: self.dpi.vertical.into(),
            density: self.density.get().into(),
        };
        let tail = ModeTail {
            depth: self.pixels.depth.0.into(),
            bits_per_pixel: self.pixels.bits_per_pixel.into(),
            bits_per_sample: self.pixels.bits_per_sample.into(),
            samples_per_pixel: self.pixels.samples_per_pixel.into(),
            invalid: self.invalid.into(),
        };
        bytes.extend_from_slice(fields.as_bytes());
        bytes.extend_from_slice(self.pixels.encoding.as_bytes_with_nul());
        bytes.extend_from_slice(tail.as_bytes());
    }

    fn decode(bytes: &mut &[u8]) -> Result<Self, DisplayStateError> {
        let fields: ModeFields = take(bytes)?;
        refuse_links(fields.links)?;
        let encoding =
            CStr::from_bytes_until_nul(bytes).map_err(|_| DisplayStateError::Truncated)?;
        *bytes = &bytes[encoding.count_bytes() + 1..];
        let tail: ModeTail = take(bytes)?;
        Ok(Self {
            number: ModeNumber(fields.number.get()),
            io_mode: IoModeId(fields.io_mode.get()),
            flags: IoModeFlags::from_bits_retain(fields.flags.get()),
            io_flags: IoModeFlags::from_bits_retain(fields.io_flags.get()),
            refresh: ModeRefreshRate(fields.refresh.get()),
            pixel_size: PixelSize::new(fields.pixel_width.get(), fields.pixel_height.get()),
            size: DesktopSize::new(fields.width.get(), fields.height.get()),
            stride: Stride(fields.row_bytes.get()),
            dpi: DotsPerInch {
                horizontal: fields.horizontal_dpi.get(),
                vertical: fields.vertical_dpi.get(),
            },
            density: euclid::Scale::new(fields.density.get()),
            pixels: PixelLayout {
                encoding: encoding.to_owned(),
                depth: PixelDepth(tail.depth.get()),
                bits_per_pixel: tail.bits_per_pixel.get(),
                bits_per_sample: tail.bits_per_sample.get(),
                samples_per_pixel: tail.samples_per_pixel.get(),
            },
            invalid: boolean(tail.invalid)?,
        })
    }
}
