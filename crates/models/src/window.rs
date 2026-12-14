//! Window placement and properties.

use crate::id::newtype;

/// The `place` argument of `SLSOrderWindow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrderPlace {
    /// Order the window out (`kCGSOrderOut`).
    Out,
    /// Above the relative window, or on top without one (`kCGSOrderAbove`).
    Above,
    /// Below the relative window, or at the bottom without one
    /// (`kCGSOrderBelow`).
    Below,
    /// On top, ignoring any relative window (`kCGSOrderIn`).
    Front,
}

impl From<i32> for OrderPlace {
    /// Unnamed values count by their sign.
    fn from(value: i32) -> Self {
        match value {
            0 => Self::Out,
            2 => Self::Front,
            1.. => Self::Above,
            ..0 => Self::Below,
        }
    }
}

impl From<OrderPlace> for i32 {
    fn from(place: OrderPlace) -> Self {
        match place {
            OrderPlace::Out => 0,
            OrderPlace::Above => 1,
            OrderPlace::Below => -1,
            OrderPlace::Front => 2,
        }
    }
}

/// The `place` argument of `SLSOrderSurface`.
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, num_enum::IntoPrimitive, num_enum::TryFromPrimitive,
)]
#[repr(i32)]
pub enum SurfacePlace {
    /// Below the relative surface, or at the bottom.
    Below = -1,
    /// Ordered out.
    Out = 0,
    /// Above the relative surface, or at the top.
    Above = 1,
}

newtype! {
    /// A `CGSBackingType`: how a window's pixels are buffered.
    BackingType(i32)
}

impl BackingType {
    /// `kCGSBackingRetained`, which callers also pass to mean the default.
    pub const RETAINED: Self = Self(0);
    /// `kCGSBackingBuffered`.
    pub const BUFFERED: Self = Self(2);
}

/// A window's 128 tag bits.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, derive_more::From, derive_more::Into)]
pub struct WindowTags(pub [u8; 16]);

impl WindowTags {
    /// Tags from the leading bytes of a caller's buffer. The rest are unset.
    pub fn from_prefix(bytes: &[u8]) -> Self {
        let mut tags = [0; 16];
        let length = bytes.len().min(tags.len());
        tags[..length].copy_from_slice(&bytes[..length]);
        Self(tags)
    }

    /// Set every bit of `mask`.
    pub fn insert(&mut self, mask: Self) {
        for (tag, mask) in self.0.iter_mut().zip(mask.0) {
            *tag |= mask;
        }
    }

    /// Clear every bit of `mask`.
    pub fn remove(&mut self, mask: Self) {
        for (tag, mask) in self.0.iter_mut().zip(mask.0) {
            *tag &= !mask;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_keep_their_values() {
        for value in [-1, 0, 1, 2] {
            assert_eq!(i32::from(OrderPlace::from(value)), value);
        }
        assert_eq!(OrderPlace::from(7), OrderPlace::Above);
        assert_eq!(OrderPlace::from(-7), OrderPlace::Below);
    }

    #[test]
    fn tags_set_and_clear_bits() {
        let mut tags = WindowTags::from_prefix(&[0b0110, 1]);
        tags.insert(WindowTags::from_prefix(&[0b0001]));
        tags.remove(WindowTags::from_prefix(&[0b0010]));
        assert_eq!(tags, WindowTags::from_prefix(&[0b0101, 1]));
    }
}
