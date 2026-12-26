//! The color spaces that clients register, and the recorded ones.

mod replies;
mod requests;

use derive_more::{AsRef, From};
use sugarplum_skylight_protocol_base::formats::plist::Plist;

pub use replies::*;
pub use requests::*;

/// A color space as CoreGraphics serializes it: a property list whose root is the bytes of an ICC profile or the name of a
/// color space. Two are equal if their bytes are.
#[derive(Clone, Debug, PartialEq, Eq, From, AsRef)]
#[from(Plist, Vec<u8>)]
#[as_ref([u8])]
pub struct SerializedColorSpace(Plist);

impl SerializedColorSpace {
    /// How many bytes it has.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }

    /// Whether it is a property list that [reads](Plist::read). What the root is, is not looked at.
    #[must_use]
    pub fn is_readable(&self) -> bool {
        self.0.read().is_some()
    }
}

#[cfg(test)]
mod tests;
