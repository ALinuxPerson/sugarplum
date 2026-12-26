//! The text field of [`Connected`], as it is laid out, and how the reply is put in a frame and read from one.

use sugarplum_models::{ConnectionId, DesktopSize, DisplayConfig, DisplayScale, RefreshRate};
use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::Connected;
use crate::{Decode, DecodeError, Encode, Frame};

/// The text field of [`Connected`].
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct DisplayText {
    width: U32,
    height: U32,
    refresh_hz: U32,
    scale: U32,
    unused: [u8; 8],
}
const _: () = assert!(size_of::<DisplayText>() == 24);

impl From<&DisplayConfig> for DisplayText {
    fn from(display: &DisplayConfig) -> Self {
        Self {
            width: display.size.width.into(),
            height: display.size.height.into(),
            refresh_hz: display.refresh.0.into(),
            scale: display.scale_factor().into(),
            unused: [0; 8],
        }
    }
}

impl From<DisplayText> for DisplayConfig {
    fn from(text: DisplayText) -> Self {
        Self {
            size: DesktopSize::new(text.width.get(), text.height.get()),
            refresh: RefreshRate(text.refresh_hz.get()),
            scale: DisplayScale::new(text.scale.get()),
        }
    }
}

impl Encode for Connected {
    fn encode_into(&self, frame: &mut Frame) {
        frame.w.set(self.connection.0);
        frame.text = zerocopy::transmute!(DisplayText::from(&self.display));
    }
}

impl Decode for Connected {
    fn decode(frame: &Frame) -> Result<Self, DecodeError> {
        let text: DisplayText = zerocopy::transmute!(frame.text);
        Ok(Self {
            connection: ConnectionId(frame.w.get()),
            display: text.into(),
        })
    }
}
