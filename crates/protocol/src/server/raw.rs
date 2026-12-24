//! What an input event puts in a frame besides its position and snapshot, as it is laid out.

use sugarplum_models::{ConnectionId, DesktopPoint, Modifiers};
use zerocopy::little_endian::U32;
use zerocopy::{FromBytes, Immutable, IntoBytes, KnownLayout};

use super::InputEvent;
use crate::Frame;

/// The text field of an input event: the [`InputSnapshot`](sugarplum_models::InputSnapshot), which leaves the last four
/// bytes unused, and the owner connection in them.
#[derive(FromBytes, IntoBytes, Immutable, KnownLayout)]
#[repr(C)]
struct OwnerText {
    _snapshot: [u8; 20],
    owner: U32,
}
const _: () = assert!(size_of::<OwnerText>() == 24);

/// The input-specific use of a frame's `w`, `h`, `arg0` and the last four bytes of `text`
/// (which [`InputSnapshot`](sugarplum_models::InputSnapshot) leaves unused), 96 bits for six values:
///
/// - `w`: the key or button code in the low 16 bits, the low 16 bits of the window-relative y in
///   the high 16.
/// - `h`: the modifiers in the low 15 bits, the key or button going down in bit 15, the high 16
///   bits of the window-relative y in the high 16.
/// - `arg0`: the window-relative x.
/// - the last four bytes of `text`: the owner connection ([`OwnerText`]).
pub(super) struct InputWords {
    pub(super) code: u32,
    pub(super) down: bool,
    pub(super) modifiers: Modifiers,
    pub(super) owner: ConnectionId,
    pub(super) window_position: DesktopPoint,
}

const DOWN_BIT: u32 = 1 << 15;
const MODIFIER_MASK: u32 = DOWN_BIT - 1;

impl InputWords {
    pub(super) const fn new(event: InputEvent, code: u32, down: bool) -> Self {
        Self {
            code,
            down,
            modifiers: event.modifiers,
            owner: event.owner,
            window_position: event.window_position,
        }
    }

    pub(super) fn store(&self, frame: &mut Frame) {
        // Evdev and XKB codes are below 0x300.
        let code = u32::from(u16::try_from(self.code).unwrap_or(u16::MAX));
        let y = self.window_position.y.cast_unsigned();
        frame.w.set(code | (y & 0xffff) << 16);
        frame.h.set(
            (self.modifiers.bits() & MODIFIER_MASK)
                | if self.down { DOWN_BIT } else { 0 }
                | (y >> 16) << 16,
        );
        frame.arg0.set(self.window_position.x);
        let text: &mut OwnerText = zerocopy::transmute_mut!(&mut frame.text);
        text.owner = self.owner.0.into();
    }

    pub(super) const fn load(frame: &Frame) -> Self {
        let (w, h) = (frame.w.get(), frame.h.get());
        let text: OwnerText = zerocopy::transmute!(frame.text);
        Self {
            code: w & 0xffff,
            down: h & DOWN_BIT != 0,
            modifiers: Modifiers::from_bits_retain(h & MODIFIER_MASK),
            owner: ConnectionId(text.owner.get()),
            window_position: DesktopPoint::new(
                frame.arg0.get(),
                ((w >> 16) | (h >> 16) << 16).cast_signed(),
            ),
        }
    }
}
