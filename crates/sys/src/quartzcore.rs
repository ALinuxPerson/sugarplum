//! `CAContext`, its layer tree and software rendering.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2_foundation::NSArray;
use objc2_quartz_core::CALayer;

use crate::coregraphics;
use crate::darwin::{Point, Raw, Rect, Size};

/// A retained `CAContext`.
#[derive(Clone)]
pub struct CaContext(Retained<AnyObject>);

// SAFETY: this only shares a retain token across threads. The rendering path is
// responsible for serializing CoreAnimation access.
unsafe impl Send for CaContext {}

impl CaContext {
    /// Retain a borrowed `CAContext`.
    ///
    /// # Safety
    /// `context` must be null or a live `CAContext`.
    pub unsafe fn retain(context: Raw) -> Option<Self> {
        // SAFETY: the caller guarantees the object is null or live.
        unsafe { Retained::retain(context.cast()) }.map(Self)
    }

    /// The root layer, if the context has one.
    pub fn layer(&self) -> Option<Layer> {
        // SAFETY: a CAContext's `layer` returns a CALayer or nil.
        let layer: Option<Retained<CALayer>> = unsafe { msg_send![&*self.0, layer] };
        layer.map(Layer)
    }
}

/// A retained `CALayer`.
pub struct Layer(Retained<CALayer>);

impl Layer {
    /// Draw the layer tree into `context` with `renderInContext:`.
    ///
    /// The context is clipped to [`Layer::drawn_bounds`] first. CoreGraphics
    /// sizes the transparency layers behind shadows and filters by the clip, so
    /// without this a Dock-sized tree in a screen-sized window blurs the screen.
    pub fn render_in(&self, context: &coregraphics::Context) {
        if let Some(area) = self.drawn_bounds() {
            context.within(area, || self.0.renderInContext(context.graphics()));
        }
    }

    /// The layer's bounds in its own coordinates, in points: CoreGraphics' doubles turned into a typed rectangle here, at the
    /// FFI boundary. The unit is [`sugarplum_models::LayerLocal`]; for a window's root layer it is the window's own space
    /// (a caller that means the window's size in desktop points says so with `cast_unit`).
    pub fn bounds(&self) -> sugarplum_models::LayerRect {
        // SAFETY: `bounds` is a documented `CALayer` property returning a `CGRect`.
        let bounds: Rect = unsafe { msg_send![&*self.0, bounds] };
        euclid::Rect::new(
            euclid::point2(bounds.origin.x, bounds.origin.y),
            euclid::size2(bounds.size.width, bounds.size.height),
        )
    }

    /// The layer's `contentsScale`: backing pixels per point.
    pub fn contents_scale(&self) -> sugarplum_models::PixelScale {
        // SAFETY: `contentsScale` is a documented `CALayer` property returning a `CGFloat`.
        let scale: f64 = unsafe { msg_send![&*self.0, contentsScale] };
        sugarplum_models::PixelScale::new(scale)
    }

    /// A rectangle covering everything the visible layers of this tree can
    /// draw, in this layer's coordinates. `None` if nothing has any area.
    pub fn drawn_bounds(&self) -> Option<Rect> {
        let mut area = None;
        include(&self.0, &self.0, &mut area);
        let [left, bottom, right, top] = area?;
        let (x, y) = (f64::floor(left), f64::floor(bottom));
        Some(Rect {
            origin: Point { x, y },
            size: Size {
                width: f64::ceil(right) - x,
                height: f64::ceil(top) - y,
            },
        })
    }
}

/// How far past its bounds a layer with filters is assumed to draw.
const FILTER_MARGIN: f64 = 32.0;

/// Grow `area` (left, bottom, right, top, in `root`'s coordinates) to cover
/// `layer` and its sublayers.
fn include(layer: &CALayer, root: &CALayer, area: &mut Option<[f64; 4]>) {
    // SAFETY: each of these reads a documented `CALayer` property.
    let hidden: Bool = unsafe { msg_send![layer, isHidden] };
    // SAFETY: as above.
    let opacity: f32 = unsafe { msg_send![layer, opacity] };
    if hidden.as_bool() || opacity <= 0.0 {
        return;
    }
    // SAFETY: as above.
    let bounds: Rect = unsafe { msg_send![layer, bounds] };
    if bounds.size.width > 0.0 && bounds.size.height > 0.0 {
        // SAFETY: as above.
        let shadow: f32 = unsafe { msg_send![layer, shadowOpacity] };
        // SAFETY: as above.
        let filters: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![layer, filters] };
        let mut margin = 0.0;
        if shadow > 0.0 {
            // SAFETY: as above.
            let radius: f64 = unsafe { msg_send![layer, shadowRadius] };
            // SAFETY: as above.
            let offset: Size = unsafe { msg_send![layer, shadowOffset] };
            margin = 3.0 * radius + offset.width.abs().max(offset.height.abs());
        }
        if filters.is_some_and(|filters| filters.count() > 0) {
            margin += FILTER_MARGIN;
        }
        let grown = Rect {
            origin: Point {
                x: bounds.origin.x - margin,
                y: bounds.origin.y - margin,
            },
            size: Size {
                width: bounds.size.width + 2.0 * margin,
                height: bounds.size.height + 2.0 * margin,
            },
        };
        // SAFETY: both arguments are live layers of one tree.
        let rect: Rect = unsafe { msg_send![layer, convertRect: grown, toLayer: root] };
        let [x0, y0] = [rect.origin.x, rect.origin.y];
        let [x1, y1] = [x0 + rect.size.width, y0 + rect.size.height];
        let [left, bottom, right, top] = area.unwrap_or([x0, y0, x1, y1]);
        *area = Some([left.min(x0), bottom.min(y0), right.max(x1), top.max(y1)]);
    }
    // SAFETY: `sublayers` returns an NSArray of CALayer or nil.
    let sublayers: Option<Retained<NSArray<CALayer>>> = unsafe { msg_send![layer, sublayers] };
    if let Some(sublayers) = sublayers {
        for index in 0..sublayers.count() {
            include(&sublayers.objectAtIndex(index), root, area);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shm::Pixels;
    use std::sync::Arc;

    #[test]
    fn layers_accept_a_bitmap_context() {
        let pixels = Arc::new(Pixels::private(4 * 4 * 3));
        let context = coregraphics::Context::bitmap(&pixels, 4, 3).expect("bitmap context");
        objc2::rc::autoreleasepool(|_| {
            Layer(CALayer::layer()).render_in(&context);
        });
    }

    #[test]
    fn drawn_bounds_cover_visible_layers_and_their_shadows() {
        let layer = |x: f64, y: f64, side: f64| {
            let layer = CALayer::layer();
            let frame = Rect {
                origin: Point { x, y },
                size: Size {
                    width: side,
                    height: side,
                },
            };
            // SAFETY: `layer` is a live `CALayer` taking a `CGRect`.
            unsafe {
                let _: () = msg_send![&layer, setFrame: frame];
            }
            layer
        };
        objc2::rc::autoreleasepool(|_| {
            let root = CALayer::layer();
            assert_eq!(Layer(root.clone()).drawn_bounds(), None);

            root.addSublayer(&layer(10.0, 20.0, 4.0));
            let shadowed = layer(100.0, 50.0, 10.0);
            let offset = Size {
                width: 0.0,
                height: 2.0,
            };
            // SAFETY: `shadowed` is a live `CALayer` taking a `float`.
            unsafe {
                let _: () = msg_send![&shadowed, setShadowOpacity: 0.5f32];
            }
            // SAFETY: `shadowed` is a live `CALayer` taking a `CGFloat`.
            unsafe {
                let _: () = msg_send![&shadowed, setShadowRadius: 5.0f64];
            }
            // SAFETY: `shadowed` is a live `CALayer` taking a `CGSize`.
            unsafe {
                let _: () = msg_send![&shadowed, setShadowOffset: offset];
            }
            root.addSublayer(&shadowed);
            let hidden = layer(900.0, 900.0, 10.0);
            // SAFETY: `hidden` is a live `CALayer` taking a `BOOL`.
            unsafe {
                let _: () = msg_send![&hidden, setHidden: Bool::YES];
            }
            root.addSublayer(&hidden);

            let area = Layer(root).drawn_bounds().expect("area");
            assert_eq!((area.origin.x, area.origin.y), (10.0, 20.0));
            assert_eq!((area.size.width, area.size.height), (117.0, 57.0));
        });
    }

    #[test]
    fn scaled_context_renders_retina_layer_across_full_backing() {
        use objc2_core_foundation::{CGPoint, CGRect, CGSize};
        use objc2_core_graphics::CGColor;

        objc2::rc::autoreleasepool(|_| {
            let layer = CALayer::layer();
            let bounds = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(4.0, 4.0));
            // SAFETY: `layer` is a live `CALayer` taking `CGRect`.
            unsafe {
                let _: () = msg_send![&layer, setBounds: bounds];
            }
            // SAFETY: `layer` is a live `CALayer` taking `CGFloat` (`f64`).
            unsafe {
                let _: () = msg_send![&layer, setContentsScale: 2.0f64];
            }
            let white = CGColor::new_generic_rgb(1.0, 1.0, 1.0, 1.0);
            layer.setBackgroundColor(Some(&white));
            let layer = Layer(layer);

            let unscaled = Arc::new(Pixels::private(8 * 8 * 4));
            let ctx1 = coregraphics::Context::bitmap(&unscaled, 8, 8).expect("unscaled");
            layer.render_in(&ctx1);
            ctx1.flush();
            let mut bytes = Vec::new();
            unscaled.write_to(&mut bytes).expect("unscaled bytes");
            assert_eq!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] != 0)
                    .count(),
                16
            );

            let scaled = Arc::new(Pixels::private(8 * 8 * 4));
            let ctx2 = coregraphics::Context::bitmap(&scaled, 8, 8).expect("scaled");
            ctx2.scale(sugarplum_models::PixelScale::new(2.0));
            layer.render_in(&ctx2);
            ctx2.flush();
            bytes.clear();
            scaled.write_to(&mut bytes).expect("scaled bytes");
            assert_eq!(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|px| px[3] != 0)
                    .count(),
                64
            );
        });
    }
}
