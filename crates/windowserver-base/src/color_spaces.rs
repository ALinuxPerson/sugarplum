//! The color spaces that are known by an identifier: the recorded ones and those that clients registered.

use sugarplum_models::ColorSpaceId;
use sugarplum_skylight_protocol::connection::{
    RECORDED_COLOR_SPACES, SerializedColorSpace, recorded_color_space,
};

use crate::mach::limits::{MAX_COLOR_SPACE_BYTES, MAX_COLOR_SPACES};

/// The color spaces clients registered (`RegisterColorSpace`) besides the recorded ones. The registry is the session's and
/// keeps them for good, as any client may later ask for one by its identifier.
#[derive(Default)]
pub(crate) struct ColorSpaces {
    /// Each registered color space. Its identifier is its place here, counted from 1.
    registered: Vec<SerializedColorSpace>,
}

impl ColorSpaces {
    /// The identifier of `color_space`, registering it if it is new; `None` once the registry is
    /// full. A recorded color space keeps its recorded identifier. The identifiers given to others are provisional: Apple's
    /// are `CGColorSpaceGetIdentifier` values, whose derivation is not known.
    pub(crate) fn register(&mut self, color_space: &SerializedColorSpace) -> Option<ColorSpaceId> {
        if let Some(&id) = RECORDED_COLOR_SPACES
            .iter()
            .find(|&&id| recorded_color_space(id).as_ref() == Some(color_space))
        {
            return Some(id);
        }
        let at = if let Some(at) = self.registered.iter().position(|held| held == color_space) {
            at
        } else {
            let held: usize = self
                .registered
                .iter()
                .map(SerializedColorSpace::byte_len)
                .sum();
            if self.registered.len() >= MAX_COLOR_SPACES
                || held.saturating_add(color_space.byte_len()) > MAX_COLOR_SPACE_BYTES
            {
                return None;
            }
            self.registered.push(color_space.clone());
            self.registered.len() - 1
        };
        u32::try_from(at + 1).ok().map(ColorSpaceId)
    }

    /// The color space `id`.
    pub(crate) fn get(&self, id: ColorSpaceId) -> Option<SerializedColorSpace> {
        recorded_color_space(id).or_else(|| {
            let at = usize::try_from(id.0.checked_sub(1)?).ok()?;
            self.registered.get(at).cloned()
        })
    }
}
