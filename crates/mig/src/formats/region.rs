//! The serialized region Big Sur's SkyLight sends for window shapes: a scanline list.
//!
//! Established from the shapes in the recordings (`goal27-mig-paired-2` and `-3`: the OOL of `CreateWindow`,
//! `ShapeWindow`, `SetWindowOpaqueShape`, `SetWindowEventShape` and the inline region of `SetWindowRegionInline`)
//! and checked against windows of known size: little-endian `i32` words,
//!
//! ```text
//! INT_MIN  band  y1  band  y2  band ... yk  band  INT_MAX
//! band := c  x...        (c = 2 + the number of x values, which are pairs [x0, x1) of one row band)
//! ```
//!
//! Every `y` is the top of the band that follows and the bottom of the one before. The first and last bands are
//! empty (`c == 2`). So an empty region is `80000000 00000002 7fffffff` (12 bytes; 22 of 22 recorded
//! `CreateWindow`s of Calculator and TextEdit carry it or a 1x1 rectangle), and the 1280x800 rectangle at the
//! origin is `80000000 2 0 4 0 500 320 2 7fffffff`. A window-button region is one band with three spans (`7 0x15
//! 0x1b 0x29 0x2f 0x3d`), which is how the format was confirmed. The word after `INT_MIN` is always 2 and is not a
//! version number as far as the samples go.

use std::marker::PhantomData;

use euclid::{Box2D, point2};
use zerocopy::FromBytes;
use zerocopy::little_endian::I32;

/// A region that is not in the scanline format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegionError {
    /// The bytes are not whole words, or end before the closing `INT_MAX`.
    #[error("the region is truncated")]
    Truncated,
    /// A word is not where the grammar puts it.
    #[error("the region is malformed at word {0}")]
    Malformed(usize),
}

/// The unit of a region whose coordinates the recordings do not tie to a frame: `CreateWindow`'s initial shape (empty,
/// 1x1 or 1280x24, at 0 0 in every sample) and the shape of `SetBackgroundEventMaskAndShape` (absent in 54 of 88 samples; the
/// others lie on the one 1280x800 display, whose origin is 0 0 in any unit). Convert
/// with [`Region::cast_unit`], which names the unit asserted.
#[derive(Clone, Copy, Debug)]
pub enum Unestablished {}

/// One band: the rows `top..bottom` and the spans `[x0, x1)` that are in the region on them. The wire's integers stay in
/// here; the public view is [`Region::boxes`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct Band {
    top: i32,
    bottom: i32,
    spans: Vec<(i32, i32)>,
}

/// A region as bands of rows, in the unit `U`: `euclid`-style, the unit is a type parameter and a region of one unit
/// cannot be given where another is expected.
pub struct Region<U> {
    bands: Vec<Band>,
    /// Whether an empty region was read as the 12-byte encoded empty region and not as no bytes at all, so that either form
    /// encodes as it was read.
    encoded_empty: bool,
    unit: PhantomData<U>,
}

impl<U> Clone for Region<U> {
    fn clone(&self) -> Self {
        Self {
            bands: self.bands.clone(),
            encoded_empty: self.encoded_empty,
            unit: PhantomData,
        }
    }
}

impl<U> Default for Region<U> {
    fn default() -> Self {
        Self {
            bands: Vec::new(),
            encoded_empty: false,
            unit: PhantomData,
        }
    }
}

impl<U> PartialEq for Region<U> {
    fn eq(&self, other: &Self) -> bool {
        // Two empty regions are equal whichever form they were sent in.
        self.bands == other.bands
    }
}

impl<U> Eq for Region<U> {}

impl<U> std::fmt::Debug for Region<U> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Region")
            .field("boxes", &self.boxes())
            .finish()
    }
}

const INT_MIN: i32 = i32::MIN;
const INT_MAX: i32 = i32::MAX;

impl<U> Region<U> {
    /// The region of one box. An empty box is the encoded empty region.
    #[must_use]
    pub fn from_box(rect: Box2D<i32, U>) -> Self {
        if rect.is_empty() || rect.is_negative() {
            return Self {
                encoded_empty: true,
                ..Self::default()
            };
        }
        Self {
            bands: vec![Band {
                top: rect.min.y,
                bottom: rect.max.y,
                spans: vec![(rect.min.x, rect.max.x)],
            }],
            encoded_empty: false,
            unit: PhantomData,
        }
    }

    /// Read a serialized region. No bytes at all is the empty region (TextEdit sends `SetWindowEventShape` that way in all
    /// four recordings, and the stub takes it).
    ///
    /// # Errors
    ///
    /// Returns [`RegionError`] if the bytes do not follow the grammar in the module documentation, or if a band or span
    /// edge is at an extreme of `i32` (the edges are arithmetic inputs later), a span is empty or inverted, or the spans of
    /// a band are not ascending and apart.
    pub fn decode(bytes: &[u8]) -> Result<Self, RegionError> {
        if bytes.is_empty() {
            return Ok(Self::default());
        }
        let words = <[I32]>::ref_from_bytes(bytes).map_err(|_| RegionError::Truncated)?;
        let mut at = 0;
        let next = |at: &mut usize| -> Result<i32, RegionError> {
            let word = words.get(*at).ok_or(RegionError::Truncated)?.get();
            *at += 1;
            Ok(word)
        };
        if next(&mut at)? != INT_MIN {
            return Err(RegionError::Malformed(0));
        }
        let mut bands = Vec::new();
        let mut top = INT_MIN;
        loop {
            let count = next(&mut at)?;
            if count < 2 || count % 2 != 0 {
                return Err(RegionError::Malformed(at - 1));
            }
            let mut xs = Vec::new();
            for _ in 0..count - 2 {
                xs.push(next(&mut at)?);
            }
            let bottom = next(&mut at)?;
            if bottom <= top {
                return Err(RegionError::Malformed(at - 1));
            }
            if !xs.is_empty() {
                // A band with spans lies between two real rows, not the sentinels.
                if top == INT_MIN || bottom == INT_MAX {
                    return Err(RegionError::Malformed(at - 1));
                }
                let spans: Vec<(i32, i32)> = xs
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| (pair[0], pair[1]))
                    .collect();
                let mut previous = i32::MIN;
                for &(x0, x1) in &spans {
                    if x0 <= previous || x1 <= x0 || x0 == INT_MIN || x1 == INT_MAX {
                        return Err(RegionError::Malformed(at - 1));
                    }
                    previous = x1;
                }
                bands.push(Band { top, bottom, spans });
            }
            if bottom == INT_MAX {
                break;
            }
            top = bottom;
        }
        if at != words.len() {
            return Err(RegionError::Malformed(at));
        }
        let encoded_empty = bands.is_empty();
        Ok(Self {
            bands,
            encoded_empty,
            unit: PhantomData,
        })
    }

    /// The serialized form: no bytes for the empty region that was read as no bytes, else the grammar of the module
    /// documentation.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        if self.is_null() {
            return Vec::new();
        }
        let mut words = vec![INT_MIN, 2];
        let mut edge = None;
        for band in &self.bands {
            if edge != Some(band.top) {
                if edge.is_some() {
                    words.extend([2]);
                }
                words.push(band.top);
            }
            words.push(i32::try_from(2 + 2 * band.spans.len()).unwrap_or(2));
            for &(x0, x1) in &band.spans {
                words.extend([x0, x1]);
            }
            words.push(band.bottom);
            edge = Some(band.bottom);
        }
        if edge.is_some() {
            words.push(2);
        }
        words.push(INT_MAX);
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    /// Whether this is no region, sent as no bytes: the client's was `NULL`. An empty region that it does have is sent as
    /// one.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        self.bands.is_empty() && !self.encoded_empty
    }

    /// Whether nothing is in the region.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.bands.is_empty()
    }

    /// The smallest box that holds the region, or `None` for an empty region.
    #[must_use]
    pub fn bounds(&self) -> Option<Box2D<i32, U>> {
        let spans = || self.bands.iter().flat_map(|band| &band.spans);
        let left = spans().map(|span| span.0).min()?;
        let right = spans().map(|span| span.1).max()?;
        let top = self.bands.first()?.top;
        let bottom = self.bands.last()?.bottom;
        Some(Box2D::new(point2(left, top), point2(right, bottom)))
    }

    /// One box for each span of each band, top to bottom.
    #[must_use]
    pub fn boxes(&self) -> Vec<Box2D<i32, U>> {
        self.bands
            .iter()
            .flat_map(|band| {
                band.spans
                    .iter()
                    .map(move |&(x0, x1)| Box2D::new(point2(x0, band.top), point2(x1, band.bottom)))
            })
            .collect()
    }

    /// The same region in another unit. This asserts that the region's numbers are in that unit; say why where it is called.
    #[must_use]
    pub fn cast_unit<V>(self) -> Region<V> {
        Region {
            bands: self.bands,
            encoded_empty: self.encoded_empty,
            unit: PhantomData,
        }
    }
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{WindowBox, WindowLocal};

    use super::*;

    type Local = Region<WindowLocal>;

    fn words(words: &[i32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    fn boxed(x0: i32, y0: i32, x1: i32, y1: i32) -> WindowBox {
        WindowBox::new(point2(x0, y0), point2(x1, y1))
    }

    #[test]
    fn the_recorded_regions_decode_to_their_windows_rectangles() {
        // CreateWindow of Calculator and TextEdit: empty, and 1x1.
        let empty = Local::decode(&words(&[INT_MIN, 2, INT_MAX])).unwrap();
        assert!(empty.is_empty());
        assert_eq!(empty.bounds(), None);
        let one = Local::decode(&words(&[INT_MIN, 2, 0, 4, 0, 1, 1, 2, INT_MAX])).unwrap();
        assert_eq!(one.bounds(), Some(boxed(0, 0, 1, 1)));
        // ShapeWindow of a 1280x800 window; the menu bar 1280x24 in SetWindowRegionInline.
        let full = Local::decode(&words(&[INT_MIN, 2, 0, 4, 0, 0x500, 0x320, 2, INT_MAX])).unwrap();
        assert_eq!(full.bounds(), Some(boxed(0, 0, 1280, 800)));
        // SetWindowEventShape of Calculator: a rectangle that starts four points outside the window.
        let event =
            Local::decode(&words(&[INT_MIN, 2, -4, 4, -4, 0x24e, 0x1e0, 2, INT_MAX])).unwrap();
        assert_eq!(event.bounds(), Some(boxed(-4, -4, 0x24e, 0x1e0)));
    }

    #[test]
    fn a_region_of_several_bands_and_spans_round_trips() {
        // The traffic-light buttons of a title bar: three spans in one band, from a recorded kPkgButtonRegion.
        let buttons = words(&[
            INT_MIN, 2, 6, 8, 7, 0x15, 0x1b, 0x29, 0x2f, 0x3d, 0x16, 2, INT_MAX,
        ]);
        let region = Local::decode(&buttons).unwrap();
        assert_eq!(
            region.boxes(),
            [
                boxed(7, 6, 0x15, 0x16),
                boxed(0x1b, 6, 0x29, 0x16),
                boxed(0x2f, 6, 0x3d, 0x16)
            ]
        );
        assert_eq!(region.bounds(), Some(boxed(7, 6, 0x3d, 0x16)));
        assert_eq!(region.encode(), buttons);
        // Two adjacent bands, the way a rounded title bar is recorded.
        let rounded = words(&[INT_MIN, 2, 0, 4, 3, 0x23e, 5, 4, 0, 0x24a, 0x1c, 2, INT_MAX]);
        let region = Local::decode(&rounded).unwrap();
        assert_eq!(region.boxes().len(), 2);
        assert_eq!(region.encode(), rounded);
        assert_eq!(
            Local::from_box(boxed(0, 0, 1280, 800)).encode(),
            words(&[INT_MIN, 2, 0, 4, 0, 0x500, 0x320, 2, INT_MAX])
        );
        assert_eq!(
            Local::from_box(boxed(0, 0, 0, 0)).encode(),
            words(&[INT_MIN, 2, INT_MAX])
        );
        // A unit is asserted explicitly, by name.
        let unplaced: Region<Unestablished> = region.clone().cast_unit();
        assert_eq!(unplaced.encode(), region.encode());
    }

    #[test]
    fn malformed_regions_are_refused() {
        assert_eq!(Local::decode(&[1, 2, 3]), Err(RegionError::Truncated));
        assert_eq!(
            Local::decode(&words(&[0, 2, INT_MAX])),
            Err(RegionError::Malformed(0))
        );
        assert_eq!(
            Local::decode(&words(&[INT_MIN, 2])),
            Err(RegionError::Truncated)
        );
        assert_eq!(
            Local::decode(&words(&[INT_MIN, 3, INT_MAX])),
            Err(RegionError::Malformed(1))
        );
        assert_eq!(
            Local::decode(&words(&[INT_MIN, 2, INT_MAX, 0])),
            Err(RegionError::Malformed(3))
        );
    }

    #[test]
    fn no_bytes_is_the_empty_region_and_keeps_its_form() {
        let none = Local::decode(&[]).unwrap();
        assert!(none.is_empty());
        assert_eq!(none.encode(), Vec::<u8>::new());
        let encoded = Local::decode(&words(&[INT_MIN, 2, INT_MAX])).unwrap();
        assert_eq!(encoded.encode(), words(&[INT_MIN, 2, INT_MAX]));
        assert_eq!(none, encoded);
    }

    #[test]
    fn extremes_inverted_and_unsorted_spans_are_refused() {
        // A band edge at the extremes, a span at the extremes, an inverted span, spans out of order or touching.
        let refused = |region: &[i32]| Local::decode(&words(region)).is_err();
        assert!(
            refused(&[INT_MIN, 4, 0, 5, 1, 2, INT_MAX]),
            "a band before the first row has no spans"
        );
        assert!(
            refused(&[INT_MIN, 2, 0, 4, INT_MIN, 5, 6, 2, INT_MAX]),
            "a span at i32::MIN"
        );
        assert!(
            refused(&[INT_MIN, 2, 0, 4, 0, INT_MAX, 6, 2, INT_MAX]),
            "a span at i32::MAX"
        );
        assert!(
            refused(&[INT_MIN, 2, 0, 4, 5, 1, 6, 2, INT_MAX]),
            "an inverted span"
        );
        assert!(
            refused(&[INT_MIN, 2, 0, 6, 5, 9, 1, 3, 6, 2, INT_MAX]),
            "spans out of order"
        );
        assert!(
            refused(&[INT_MIN, 2, 0, 6, 1, 3, 3, 9, 6, 2, INT_MAX]),
            "touching spans"
        );
        assert!(!refused(&[INT_MIN, 2, 0, 6, 1, 3, 4, 9, 6, 2, INT_MAX]));
    }
}
