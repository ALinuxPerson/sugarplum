//! `CAContext`, its layer tree and software rendering.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{msg_send, sel};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSArray, NSString};
use objc2_quartz_core::CALayer;
use sugarplum_models::LayerRect;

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
    pub fn bounds(&self) -> LayerRect {
        // SAFETY: `bounds` is a documented `CALayer` property returning a `CGRect`.
        let bounds: Rect = unsafe { msg_send![&*self.0, bounds] };
        typed(bounds)
    }

    /// The layer's `contentsScale`: backing pixels per point.
    pub fn contents_scale(&self) -> sugarplum_models::PixelScale {
        // SAFETY: `contentsScale` is a documented `CALayer` property returning a `CGFloat`.
        let scale: f64 = unsafe { msg_send![&*self.0, contentsScale] };
        sugarplum_models::PixelScale::new(scale)
    }

    /// Describe the layers of this tree, hidden ones included, up to [`LayerTree::MAX_LAYERS`] of them.
    pub fn describe(&self) -> LayerTree {
        let mut tree = LayerTree {
            layers: Vec::new(),
            cut: false,
        };
        tree.add(&self.0, &self.0, 0);
        tree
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

/// The bounds of `layer` in the coordinates of `root`, a layer of the same tree.
fn bounds_in(layer: &CALayer, root: &CALayer) -> Rect {
    // SAFETY: `bounds` is a documented `CALayer` property returning a `CGRect`.
    let bounds: Rect = unsafe { msg_send![layer, bounds] };
    // SAFETY: both are live layers of one tree.
    unsafe { msg_send![layer, convertRect: bounds, toLayer: root] }
}

/// [`bounds_in`], typed.
fn frame_in(layer: &CALayer, root: &CALayer) -> LayerRect {
    typed(bounds_in(layer, root))
}

/// What a layer looks like, for a log.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerDescription {
    /// How many layers are above it: 0 for the root.
    pub depth: usize,
    /// The name of its Objective-C class.
    pub class: String,
    /// Its bounds in the root layer's coordinates.
    pub frame: LayerRect,
    /// Its bounds in its own coordinates.
    pub bounds: LayerRect,
    /// `isHidden`.
    pub hidden: bool,
    /// `opacity`.
    pub opacity: f32,
    /// `cornerRadius`.
    pub corner_radius: f64,
    /// `masksToBounds`.
    pub masks_to_bounds: bool,
    /// The components of `backgroundColor` in its own color space, the last of which is the alpha.
    pub background_color: Option<Vec<f64>>,
    /// Whether `contents` is set.
    pub has_contents: bool,
    /// The class and name of `compositingFilter`, or its text if it is a string.
    pub compositing_filter: Option<String>,
    /// The class and name of each of the `filters`.
    pub filters: Vec<String>,
    /// The class and name of each of the `backgroundFilters`.
    pub background_filters: Vec<String>,
}

/// The layers of a tree, each before its sublayers.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerTree {
    /// The layers, hidden ones included.
    pub layers: Vec<LayerDescription>,
    /// Whether the tree has more layers than [`LayerTree::MAX_LAYERS`] or [`LayerTree::MAX_DEPTH`] let in.
    pub cut: bool,
}

impl LayerTree {
    /// The most layers described.
    pub const MAX_LAYERS: usize = 512;
    /// The depth of the deepest layers described.
    pub const MAX_DEPTH: usize = 32;

    fn add(&mut self, layer: &CALayer, root: &CALayer, depth: usize) {
        if self.layers.len() >= Self::MAX_LAYERS || depth > Self::MAX_DEPTH {
            self.cut = true;
            return;
        }
        self.layers.push(LayerDescription::of(layer, root, depth));
        // SAFETY: `sublayers` returns an NSArray of CALayer or nil.
        let sublayers: Option<Retained<NSArray<CALayer>>> = unsafe { msg_send![layer, sublayers] };
        if let Some(sublayers) = sublayers {
            for index in 0..sublayers.count() {
                self.add(&sublayers.objectAtIndex(index), root, depth + 1);
            }
        }
    }
}

impl LayerDescription {
    fn of(layer: &CALayer, root: &CALayer, depth: usize) -> Self {
        /// The components of a color.
        fn components(color: &CGColor) -> Vec<f64> {
            let count = CGColor::number_of_components(Some(color));
            let first = CGColor::components(Some(color));
            if first.is_null() {
                return Vec::new();
            }
            // SAFETY: a color's components are `count` numbers that live as long as the color.
            unsafe { std::slice::from_raw_parts(first, count) }.to_vec()
        }

        /// A filter: a string's text, and any other object's class, with its `type` and `name` if it has them.
        fn filter(filter: &AnyObject) -> String {
            if let Some(text) = filter.downcast_ref::<NSString>() {
                return format!("{:?}", text.to_string());
            }
            let class = filter.class().name().to_string_lossy();
            // SAFETY: every object a layer holds is an `NSObject`, which answers `respondsToSelector:`.
            let has_type: bool = unsafe { msg_send![filter, respondsToSelector: sel!(type)] };
            let kind: Option<Retained<NSString>> = if has_type {
                // SAFETY: only `CAFilter` among the filter classes has a `type`, which is an NSString or nil.
                unsafe { msg_send![filter, type] }
            } else {
                None
            };
            // SAFETY: as above.
            let has_name: bool = unsafe { msg_send![filter, respondsToSelector: sel!(name)] };
            let name: Option<Retained<NSString>> = if has_name {
                // SAFETY: the `name` of `CAFilter` and `CIFilter` is an NSString or nil.
                unsafe { msg_send![filter, name] }
            } else {
                None
            };
            let text = |text: Option<Retained<NSString>>| {
                text.map_or_else(|| "-".into(), |text| text.to_string())
            };
            format!("{class}(type {}, name {})", text(kind), text(name))
        }

        fn filters(array: Option<Retained<NSArray<AnyObject>>>) -> Vec<String> {
            array.map_or_else(Vec::new, |array| {
                (0..array.count())
                    .map(|index| filter(&array.objectAtIndex(index)))
                    .collect()
            })
        }

        // SAFETY: each of these reads a documented `CALayer` property.
        let bounds: Rect = unsafe { msg_send![layer, bounds] };
        // SAFETY: as above.
        let hidden: Bool = unsafe { msg_send![layer, isHidden] };
        // SAFETY: as above.
        let masks: Bool = unsafe { msg_send![layer, masksToBounds] };
        // SAFETY: as above.
        let contents: Option<Retained<AnyObject>> = unsafe { msg_send![layer, contents] };
        // SAFETY: as above.
        let compositing: Option<Retained<AnyObject>> =
            unsafe { msg_send![layer, compositingFilter] };
        Self {
            depth,
            class: AnyObject::class(layer)
                .name()
                .to_string_lossy()
                .into_owned(),
            frame: frame_in(layer, root),
            bounds: typed(bounds),
            hidden: hidden.as_bool(),
            // SAFETY: as above.
            opacity: unsafe { msg_send![layer, opacity] },
            // SAFETY: as above.
            corner_radius: unsafe { msg_send![layer, cornerRadius] },
            masks_to_bounds: masks.as_bool(),
            background_color: layer.backgroundColor().map(|color| components(&color)),
            has_contents: contents.is_some(),
            compositing_filter: compositing.map(|object| filter(&object)),
            // SAFETY: as above.
            filters: filters(unsafe { msg_send![layer, filters] }),
            // SAFETY: as above.
            background_filters: filters(unsafe { msg_send![layer, backgroundFilters] }),
        }
    }
}

/// A rectangle of a layer's own space, from CoreGraphics' doubles.
const fn typed(rect: Rect) -> LayerRect {
    LayerRect::new(
        euclid::point2(rect.origin.x, rect.origin.y),
        euclid::size2(rect.size.width, rect.size.height),
    )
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
    use objc2::class;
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
    fn a_tree_is_described_with_its_hidden_layers_and_filters() {
        let rect = |x, y, width, height| {
            LayerRect::new(euclid::point2(x, y), euclid::size2(width, height))
        };
        objc2::rc::autoreleasepool(|_| {
            let root = CALayer::layer();
            let child = CALayer::layer();
            let frame = Rect {
                origin: Point { x: 10.0, y: 20.0 },
                size: Size {
                    width: 30.0,
                    height: 40.0,
                },
            };
            // SAFETY: `child` is a live `CALayer` taking a `CGRect`.
            unsafe {
                let _: () = msg_send![&child, setFrame: frame];
            }
            // SAFETY: `child` is a live `CALayer` taking a `BOOL`.
            unsafe {
                let _: () = msg_send![&child, setHidden: Bool::YES];
            }
            // SAFETY: `child` is a live `CALayer` taking an object.
            unsafe {
                let _: () =
                    msg_send![&child, setCompositingFilter: &*NSString::from_str("plusDarker")];
            }
            child.setBackgroundColor(Some(&CGColor::new_generic_rgb(0.25, 0.5, 0.75, 1.0)));
            // SAFETY: `filterWithType:` takes a string and returns a `CAFilter`.
            let blur: Retained<AnyObject> = unsafe {
                msg_send![class!(CAFilter), filterWithType: &*NSString::from_str("gaussianBlur")]
            };
            // SAFETY: `child` is a live `CALayer` taking an array.
            unsafe {
                let _: () = msg_send![&child, setFilters: &*NSArray::from_retained_slice(&[blur])];
            }
            root.addSublayer(&child);

            let tree = Layer(root).describe();
            assert!(!tree.cut);
            let [root, child] = &tree.layers[..] else {
                panic!("expected two layers in {tree:?}")
            };
            assert_eq!((root.depth, root.class.as_str()), (0, "CALayer"));
            assert_eq!((root.hidden, root.opacity), (false, 1.0));
            assert_eq!((&root.background_color, root.has_contents), (&None, false));
            assert_eq!((child.depth, child.hidden), (1, true));
            assert_eq!(child.frame, rect(10.0, 20.0, 30.0, 40.0));
            assert_eq!(child.bounds, rect(0.0, 0.0, 30.0, 40.0));
            assert_eq!(child.background_color, Some(vec![0.25, 0.5, 0.75, 1.0]));
            assert_eq!(child.compositing_filter.as_deref(), Some("\"plusDarker\""));
            assert_eq!(
                child.filters,
                ["CAFilter(type gaussianBlur, name gaussianBlur)"]
            );
            assert_eq!(child.background_filters, Vec::<String>::new());
        });
    }

    #[test]
    fn a_description_of_a_tree_stops_at_its_limits() {
        objc2::rc::autoreleasepool(|_| {
            let wide = CALayer::layer();
            for _ in 0..LayerTree::MAX_LAYERS {
                wide.addSublayer(&CALayer::layer());
            }
            let tree = Layer(wide).describe();
            assert_eq!((tree.layers.len(), tree.cut), (LayerTree::MAX_LAYERS, true));

            let root = CALayer::layer();
            let mut parent = root.clone();
            for _ in 0..=LayerTree::MAX_DEPTH {
                let child = CALayer::layer();
                parent.addSublayer(&child);
                parent = child;
            }
            let tree = Layer(root).describe();
            assert_eq!(
                (tree.layers.len(), tree.cut),
                (LayerTree::MAX_DEPTH + 1, true)
            );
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
