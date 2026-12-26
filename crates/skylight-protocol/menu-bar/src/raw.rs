//! The array of bars and the attributes of [`SetMenuBars`] as they are laid out, and how the request is decoded and
//! encoded.

use color::AlphaColor;
use euclid::{point2, size2};
use sugarplum_models::{DesktopLength, DisplayId, MenuBarTitle, MessageId, SpaceId, WindowId};
use sugarplum_skylight_protocol_base::body::BodyReader;
use sugarplum_skylight_protocol_base::message::{Message, MessageBuilder, MigError};
use sugarplum_skylight_protocol_base::routine::RequestMessage;
use zerocopy::little_endian::{F32, F64, I32, U32, U64};
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::{MenuBar, MenuBarAttributes, MenuBarImage, SetMenuBars};

/// A boolean as the client sends it: one byte, the only one the stub reads, and padding.
#[derive(Clone, Copy, FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBool {
    value: u8,
    pad: [u8; 3],
}

impl RawBool {
    const fn get(self) -> bool {
        self.value != 0
    }
}

impl From<bool> for RawBool {
    fn from(value: bool) -> Self {
        Self {
            value: value.into(),
            pad: [0; 3],
        }
    }
}

/// The attributes: the message body after the number of bars.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawAttributes {
    full_screen_fill_window: U32,
    full_screen_apple_window: U32,
    filter: U32,
    active_material: I32,
    inactive_material: I32,
    title_material: I32,
    title_tint: [F32; 4],
    hidden_userspace_bar: RawBool,
    rtl: RawBool,
    increased_contrast: RawBool,
    reduce_transparency: RawBool,
}
const _: () = assert!(size_of::<RawAttributes>() == 56);

/// The windows of a [`MenuBarImage`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawImage {
    window: U32,
    light: U32,
    dark: U32,
}
const _: () = assert!(size_of::<RawImage>() == 12);

/// The [`MenuBar::available_space`] of a bar whose app did not give it.
const NO_AVAILABLE_SPACE: i32 = -1;

/// One element of the out-of-line array. Its fields are not naturally aligned.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct RawBar {
    image: RawImage,
    inactive_image: RawImage,
    flags: U32,
    display: U32,
    space: U64,
    reveal: F32,
    reveal_duration: F32,
    available_space: I32,
    titles: [[F64; 4]; 2],
}
const _: () = assert!(size_of::<RawBar>() == 116 && align_of::<RawBar>() == 1);

impl From<&RawAttributes> for MenuBarAttributes {
    fn from(raw: &RawAttributes) -> Self {
        Self {
            full_screen_fill_window: WindowId(raw.full_screen_fill_window.get()),
            full_screen_apple_window: WindowId(raw.full_screen_apple_window.get()),
            filter: raw.filter.get(),
            active_material: raw.active_material.get(),
            inactive_material: raw.inactive_material.get(),
            title_material: raw.title_material.get(),
            title_tint: AlphaColor::new(raw.title_tint.map(F32::get)),
            hidden_userspace_bar: raw.hidden_userspace_bar.get(),
            rtl: raw.rtl.get(),
            increased_contrast: raw.increased_contrast.get(),
            reduce_transparency: raw.reduce_transparency.get(),
        }
    }
}

impl From<&MenuBarAttributes> for RawAttributes {
    fn from(attributes: &MenuBarAttributes) -> Self {
        Self {
            full_screen_fill_window: attributes.full_screen_fill_window.0.into(),
            full_screen_apple_window: attributes.full_screen_apple_window.0.into(),
            filter: attributes.filter.into(),
            active_material: attributes.active_material.into(),
            inactive_material: attributes.inactive_material.into(),
            title_material: attributes.title_material.into(),
            title_tint: attributes.title_tint.components.map(F32::new),
            hidden_userspace_bar: attributes.hidden_userspace_bar.into(),
            rtl: attributes.rtl.into(),
            increased_contrast: attributes.increased_contrast.into(),
            reduce_transparency: attributes.reduce_transparency.into(),
        }
    }
}

impl From<&RawImage> for MenuBarImage {
    fn from(raw: &RawImage) -> Self {
        Self {
            window: WindowId(raw.window.get()),
            light: WindowId(raw.light.get()),
            dark: WindowId(raw.dark.get()),
        }
    }
}

impl From<MenuBarImage> for RawImage {
    fn from(image: MenuBarImage) -> Self {
        Self {
            window: image.window.0.into(),
            light: image.light.0.into(),
            dark: image.dark.0.into(),
        }
    }
}

impl From<&RawBar> for MenuBar {
    fn from(raw: &RawBar) -> Self {
        Self {
            image: (&raw.image).into(),
            inactive_image: (&raw.inactive_image).into(),
            flags: raw.flags.get(),
            display: DisplayId(raw.display.get()),
            space: SpaceId(raw.space.get()),
            reveal: raw.reveal.get(),
            reveal_duration: raw.reveal_duration.get(),
            available_space: match raw.available_space.get() {
                NO_AVAILABLE_SPACE => None,
                space => Some(DesktopLength::new(space)),
            },
            titles: raw.titles.map(|title| {
                let [x, y, width, height] = title.map(F64::get);
                MenuBarTitle::new(point2(x, y), size2(width, height))
            }),
        }
    }
}

impl From<&MenuBar> for RawBar {
    fn from(bar: &MenuBar) -> Self {
        Self {
            image: bar.image.into(),
            inactive_image: bar.inactive_image.into(),
            flags: bar.flags.into(),
            display: bar.display.0.into(),
            space: bar.space.0.into(),
            reveal: bar.reveal.into(),
            reveal_duration: bar.reveal_duration.into(),
            available_space: bar
                .available_space
                .map_or(NO_AVAILABLE_SPACE, DesktopLength::get)
                .into(),
            titles: bar.titles.map(|MenuBarTitle { origin, size }| {
                [origin.x, origin.y, size.width, size.height].map(F64::new)
            }),
        }
    }
}

impl RequestMessage for SetMenuBars {
    const ID: MessageId = MessageId(29490);
    type Reply = ();

    /// A region that ends in part of a bar is `MIG_TYPE_ERROR` too. (The stub lets it, but the client never sends one.)
    fn decode(message: &Message<'_>) -> Result<Self, MigError> {
        let mut body = BodyReader::with_regions(message, 1)?;
        let bars = body.region(size_of::<RawBar>())?;
        let attributes: RawAttributes = body.fixed()?;
        body.finish()?;
        let bars = <[RawBar]>::ref_from_bytes(bars).map_err(|_| MigError::TypeError)?;
        Ok(Self {
            bars: bars.iter().map(MenuBar::from).collect(),
            attributes: (&attributes).into(),
        })
    }

    fn encode(&self) -> Vec<u8> {
        let bars: Vec<RawBar> = self.bars.iter().map(RawBar::from).collect();
        MessageBuilder::request(Self::ID)
            .ndr()
            .counted_region(bars.as_bytes(), size_of::<RawBar>())
            .fixed(&RawAttributes::from(&self.attributes))
            .build()
    }
}
