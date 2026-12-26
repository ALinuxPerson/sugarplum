//! The transforms a window is drawn with, which leave its frame alone.

use std::collections::BTreeMap;

use euclid::{Rect, Size2D, Transform2D};
use sugarplum_models::{Desktop, DesktopRect, TransformPlacement, WindowLocal};

/// The most transforms one window keeps. The limit is ours: an app has been seen to use two.
const MAX_TRANSFORMS: usize = 16;

/// One of a window's transforms, as its app sent it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowTransform {
    /// The options it came with, whose meaning is not known.
    pub options: u32,
    /// The inverse of what is drawn: from a point of the picture to the point of the window that is shown there, both from
    /// the top left corner of the window's frame.
    pub transform: Transform2D<f32, WindowLocal, WindowLocal>,
}

/// Why a window does not take a transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TransformError {
    /// It has no inverse, or a number of it is not finite.
    #[error("the transform cannot be inverted")]
    Singular,
    /// The window has too many already.
    #[error("the window has {MAX_TRANSFORMS} transforms already")]
    TooMany,
}

/// A window's transforms.
#[derive(Debug, Default)]
pub(crate) struct Transforms(BTreeMap<TransformPlacement, WindowTransform>);

impl Transforms {
    /// Keep a transform in place of the one with its placement, or drop that one for an identity. Returns whether anything
    /// changed.
    pub fn set(
        &mut self,
        placement: TransformPlacement,
        new: WindowTransform,
    ) -> Result<bool, TransformError> {
        let numbers = new.transform.to_array();
        let determinant = new.transform.cast::<f64>().determinant();
        if determinant == 0.0 || !numbers.iter().all(|number| number.is_finite()) {
            return Err(TransformError::Singular);
        }
        if new.transform == Transform2D::identity() {
            return Ok(self.0.remove(&placement).is_some());
        }
        if self.0.len() >= MAX_TRANSFORMS && !self.0.contains_key(&placement) {
            return Err(TransformError::TooMany);
        }
        Ok(self.0.insert(placement, new) != Some(new))
    }

    /// The transform with this placement.
    pub fn get(&self, placement: TransformPlacement) -> Option<WindowTransform> {
        self.0.get(&placement).copied()
    }

    /// The transform from desktop points to the window's own: from the frame's corner, then each one in the order of its
    /// placement.
    pub fn main(&self, frame: DesktopRect) -> Transform2D<f64, Desktop, WindowLocal> {
        // Subtracted from 0 and not negated, which would make a 0 a -0.
        let (x, y) = (f64::from(frame.origin.x), f64::from(frame.origin.y));
        self.0
            .values()
            .fold(Transform2D::translation(0.0 - x, 0.0 - y), |main, next| {
                main.then(&next.transform.cast())
            })
    }

    /// Where the picture of a window with this frame is, or `None` if the transforms do more than scale and move it.
    pub fn picture(&self, frame: DesktopRect) -> Option<Rect<f64, Desktop>> {
        if self.0.is_empty() {
            return Some(frame.to_f64());
        }
        let main = self.main(frame);
        let upright = main.m12 == 0.0 && main.m21 == 0.0 && main.m11 > 0.0 && main.m22 > 0.0;
        let size: Size2D<f64, WindowLocal> = frame.size.to_f64().cast_unit();
        let picture = main.inverse()?.outer_transformed_rect(&size.into());
        (upright && picture.is_finite()).then_some(picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPENING: TransformPlacement = TransformPlacement(0x800_0000);
    const SLIDE: TransformPlacement = TransformPlacement(0x800_0001);
    /// TextEdit's window as it opens.
    const FRAME: DesktopRect = DesktopRect::new(118, 54, 586, 476);

    fn scaled(scale: f32, tx: f32, ty: f32) -> WindowTransform {
        WindowTransform {
            options: 0,
            transform: Transform2D::new(scale, 0.0, 0.0, scale, tx, ty),
        }
    }

    fn assert_near(rect: Rect<f64, Desktop>, want: [f64; 4]) {
        let got = [
            rect.origin.x,
            rect.origin.y,
            rect.size.width,
            rect.size.height,
        ];
        let near = |(got, want): (&f64, &f64)| (got - want).abs() < 1e-2;
        assert!(got.iter().zip(&want).all(near), "{got:?} is not {want:?}");
    }

    #[test]
    fn a_picture_is_the_frame_through_the_inverse() {
        let mut transforms = Transforms::default();
        assert_eq!(transforms.picture(FRAME), Some(FRAME.to_f64()));
        // The first recorded step of the opening animation: a thousandth of the size, about the window's centre.
        let first = scaled(1000.0, -292_707.0, -237_762.0);
        assert_eq!(transforms.set(OPENING, first), Ok(true));
        assert_eq!(transforms.set(OPENING, first), Ok(false), "nothing new");
        let picture = transforms.picture(FRAME).unwrap();
        assert_near(picture, [410.707, 291.762, 0.586, 0.476]);
        // A slide on its own: the picture is 31.58 points above the frame.
        assert_eq!(transforms.set(OPENING, scaled(1.0, 0.0, 0.0)), Ok(true));
        assert_eq!(transforms.set(SLIDE, scaled(1.0, 0.0, 31.58)), Ok(true));
        let picture = transforms.picture(FRAME).unwrap();
        assert_near(picture, [118.0, 22.42, 586.0, 476.0]);
    }

    #[test]
    fn transforms_combine_in_the_order_of_their_placements() {
        // Set in the other order than they apply in.
        let mut transforms = Transforms::default();
        assert_eq!(transforms.set(SLIDE, scaled(1.0, 10.0, 0.0)), Ok(true));
        assert_eq!(transforms.set(OPENING, scaled(2.0, 0.0, 0.0)), Ok(true));
        // Twice the scale, then 10 points on: a picture of half the size, whose left edge is 5 points to the left.
        let picture = transforms.picture(FRAME).unwrap();
        assert_near(picture, [113.0, 54.0, 293.0, 238.0]);
        // The recorded main transform while a window opened, for the frame's corner and the scale set before.
        let mut transforms = Transforms::default();
        let step = scaled(11.815_763, -3_169.019, -2_574.152);
        assert_eq!(transforms.set(OPENING, step), Ok(true));
        let main = transforms.main(FRAME);
        assert!((main.m31 - -4_563.279).abs() < 1e-2 && (main.m32 - -3_212.203).abs() < 1e-2);
    }

    #[test]
    fn an_identity_removes_a_transform_and_a_singular_one_changes_nothing() {
        let mut transforms = Transforms::default();
        let identity = scaled(1.0, 0.0, 0.0);
        assert_eq!(transforms.set(OPENING, identity), Ok(false));
        let kept = scaled(2.0, 1.0, 1.0);
        assert_eq!(transforms.set(OPENING, kept), Ok(true));
        for bad in [
            scaled(0.0, 0.0, 0.0),
            scaled(f32::NAN, 0.0, 0.0),
            scaled(1.0, f32::INFINITY, 0.0),
        ] {
            assert_eq!(transforms.set(OPENING, bad), Err(TransformError::Singular));
        }
        assert_eq!(transforms.get(OPENING), Some(kept));
        assert_eq!(transforms.set(OPENING, identity), Ok(true));
        assert_eq!(transforms.get(OPENING), None);
    }

    #[test]
    fn a_window_keeps_a_limited_number_of_transforms() {
        let mut transforms = Transforms::default();
        for placement in 0..16 {
            let placement = TransformPlacement(placement);
            assert_eq!(transforms.set(placement, scaled(2.0, 0.0, 0.0)), Ok(true));
        }
        let one_more = transforms.set(TransformPlacement(16), scaled(2.0, 0.0, 0.0));
        assert_eq!(one_more, Err(TransformError::TooMany));
        // One that is there can still change.
        let changed = transforms.set(TransformPlacement(3), scaled(3.0, 0.0, 0.0));
        assert_eq!(changed, Ok(true));
    }

    #[test]
    fn a_turned_mirrored_or_overflowing_picture_has_no_place() {
        let turned = Transform2D::new(0.0, 1.0, -1.0, 0.0, 0.0, 0.0);
        let sheared = Transform2D::new(1.0, 0.5, 0.0, 1.0, 0.0, 0.0);
        let mirrored = Transform2D::new(-1.0, 0.0, 0.0, 1.0, 0.0, 0.0);
        for transform in [turned, sheared, mirrored] {
            let mut transforms = Transforms::default();
            let kept = WindowTransform {
                options: 0,
                transform,
            };
            assert_eq!(transforms.set(OPENING, kept), Ok(true));
            assert_eq!(transforms.picture(FRAME), None, "{transform:?}");
            assert_eq!(transforms.get(OPENING), Some(kept));
        }
    }
}
