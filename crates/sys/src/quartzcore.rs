//! `CAContext`, its layer tree and software rendering.

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{Message, msg_send, sel};
use objc2_core_graphics::CGColor;
use objc2_foundation::{NSArray, NSString};
use objc2_quartz_core::{CALayer, CATransaction};
use sugarplum_models::{ContextId, LayerRect};

use crate::coregraphics::{self, RoundedRect};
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

    /// The live context of this process with this `contextId`, among `+[CAContext allContexts]`.
    pub fn find(context_id: ContextId) -> Option<Self> {
        let class = AnyClass::get(c"CAContext")?;
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: `allContexts` returns an NSArray of CAContext.
            let all: Option<Retained<NSArray<AnyObject>>> =
                unsafe { msg_send![class, allContexts] };
            let all = all?;
            (0..all.count()).find_map(|index| {
                let context = all.objectAtIndex(index);
                // SAFETY: a CAContext answers `contextId` with a u32.
                let found: u32 = unsafe { msg_send![&context, contextId] };
                (found == context_id.0).then_some(Self(context))
            })
        })
    }

    /// A context of this process with one gray layer of this size that has a shadow, for tests that link QuartzCore.
    #[cfg(feature = "link-frameworks")]
    #[doc(hidden)]
    pub fn shadowed_square(side: f64, gray: f64) -> Option<Self> {
        let class = AnyClass::get(c"CAContext")?;
        // SAFETY: `localContext` returns a CAContext.
        let context: Option<Retained<AnyObject>> = unsafe { msg_send![class, localContext] };
        let context = context?;
        let root = CALayer::layer();
        let layer = CALayer::layer();
        let frame = Rect {
            origin: Point { x: 0.0, y: 0.0 },
            size: Size {
                width: side,
                height: side,
            },
        };
        // SAFETY: `layer` is a live `CALayer` taking a `CGRect`.
        unsafe {
            let _: () = msg_send![&layer, setFrame: frame];
        }
        // SAFETY: `layer` is a live `CALayer` taking a `float`.
        unsafe {
            let _: () = msg_send![&layer, setShadowOpacity: 1.0f32];
        }
        layer.setBackgroundColor(Some(&CGColor::new_generic_gray(gray, 1.0)));
        root.addSublayer(&layer);
        // SAFETY: `context` is a live `CAContext` taking a `CALayer`.
        unsafe {
            let _: () = msg_send![&context, setLayer: &*root];
        }
        Some(Self(context))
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
    /// Draw the layer tree into `context` with `renderInContext:`. Without `shadows`, layers draw as if their shadow opacity
    /// were zero, which saves the Gaussian blur CoreGraphics runs on the CPU for each shadow.
    ///
    /// The context is clipped to [`Layer::drawn_bounds`] first. CoreGraphics
    /// sizes the transparency layers behind shadows and filters by the clip, so
    /// without this a Dock-sized tree in a screen-sized window blurs the screen.
    pub fn render_in(&self, context: &coregraphics::Context, shadows: bool) {
        let draw = || {
            if let Some(area) = self.drawn_bounds() {
                context.within(area, || self.0.renderInContext(context.graphics()));
            }
        };
        if shadows {
            draw();
            return;
        }
        let mut shadowed = Vec::new();
        collect_shadows(&self.0, &mut shadowed);
        set_shadows(&shadowed, |_| 0.0);
        draw();
        set_shadows(&shadowed, |original| original);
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

    /// The solid panel to fill in behind this tree once it is drawn with [`Layer::render_in`], if it needs one.
    ///
    /// Big Sur's `renderInContext:` loses what is under a layer whose `compositingFilter` is `plusD` (plus darker), the
    /// blending of a light menu's enabled labels: where such a layer draws, the opaque panel below it is replaced by nearly
    /// transparent pixels, so what is behind the window shows through. Measured on macOS with a real `NSMenu` too. Filling the
    /// context before the drawing does not help, and drawing without the filter loses the whole panel.
    ///
    /// Filling the panel's color in behind the drawing closes the holes. The labels are then blended as ordinary drawing and
    /// not as plus darker, so they are a little lighter than on macOS.
    ///
    /// Only `plusD` is looked for. `plusL`, the counterpart in dark menus, did not do this in a plain test, and is not
    /// checked in a real dark menu.
    pub fn underlay(&self) -> Underlay {
        /// The first visible layer of the tree under `layer`, in the order they are drawn, whose compositing filter is
        /// `plusD`. The opaque layers with an opaque background color that are drawn before it go in `solid`. `opaque` is
        /// whether everything above `layer` is.
        ///
        /// This runs for every window on every tick. It reads at most five properties of a layer, and stops at the one it
        /// finds. It takes layers with different `zPosition`s in the order of the tree.
        fn first_plus_darker(
            layer: &CALayer,
            opaque: bool,
            solid: &mut Vec<Retained<CALayer>>,
        ) -> Option<Retained<CALayer>> {
            // SAFETY: each of these reads a documented `CALayer` property.
            let hidden: Bool = unsafe { msg_send![layer, isHidden] };
            // SAFETY: as above.
            let opacity: f32 = unsafe { msg_send![layer, opacity] };
            if hidden.as_bool() || opacity <= 0.0 {
                return None;
            }
            // SAFETY: as above.
            let filter: Option<Retained<AnyObject>> =
                unsafe { msg_send![layer, compositingFilter] };
            if let Some(name) = filter
                .as_ref()
                .and_then(|filter| filter.downcast_ref::<NSString>())
                && name.to_string() == "plusD"
            {
                return Some(Retained::from(layer));
            }
            let opaque = opaque && opacity >= 1.0 && filter.is_none();
            if opaque
                && layer
                    .backgroundColor()
                    .is_some_and(|color| CGColor::alpha(Some(&color)) >= 1.0)
            {
                solid.push(Retained::from(layer));
            }
            // SAFETY: `sublayers` returns an NSArray of CALayer or nil.
            let sublayers: Option<Retained<NSArray<CALayer>>> =
                unsafe { msg_send![layer, sublayers] };
            let sublayers = sublayers?;
            (0..sublayers.count())
                .find_map(|index| first_plus_darker(&sublayers.objectAtIndex(index), opaque, solid))
        }

        let root = &*self.0;
        let mut solid = Vec::new();
        let Some(filtered) = first_plus_darker(root, true, &mut solid) else {
            return Underlay::NotNeeded;
        };
        let area = frame_in(&filtered, root).to_box2d();
        solid
            .iter()
            .rev()
            .filter(|layer| {
                // The frames went through different sums on their way to the root's coordinates.
                let frame = frame_in(layer, root).inflate(FRAME_ERROR, FRAME_ERROR);
                frame.to_box2d().contains_box(&area)
            })
            .find_map(|layer| SolidPanel::of(layer, root))
            .map_or(Underlay::Missing, Underlay::Panel)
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

/// What a drawn layer tree needs filled in behind it: see [`Layer::underlay`].
#[derive(Debug)]
pub enum Underlay {
    /// Nothing: no visible layer has the filter that makes holes.
    NotNeeded,
    /// Something, but no solid layer below the one with the filter covers it.
    Missing,
    /// This panel.
    Panel(SolidPanel),
}

/// An opaque layer of one color, and what cuts it off.
#[derive(Debug)]
pub struct SolidPanel {
    color: Retained<CGColor>,
    /// The panel and the layers above it that clip it, in the root's coordinates.
    clips: Vec<RoundedRect>,
}

impl SolidPanel {
    /// Fill the panel in behind what `context` has, in the root layer's coordinates. Its corners stay as they are.
    pub fn fill_behind(&self, context: &coregraphics::Context) {
        context.fill_behind(&self.color, &self.clips);
    }

    /// The panel that `panel` is in the tree of `root`, or `None` if a mask layer gives it another shape than a rounded
    /// rectangle.
    fn of(panel: &CALayer, root: &CALayer) -> Option<Self> {
        let color = panel.backgroundColor()?;
        let mut clips = Vec::new();
        let mut next = Some(Retained::from(panel));
        while let Some(layer) = next {
            // SAFETY: `mask` is a documented `CALayer` property, a CALayer or nil.
            let mask: Option<Retained<CALayer>> = unsafe { msg_send![&layer, mask] };
            if mask.is_some() {
                return None;
            }
            // SAFETY: `masksToBounds` is a documented `CALayer` property returning a `BOOL`.
            let clipping: Bool = unsafe { msg_send![&layer, masksToBounds] };
            // A layer's own background has its rounded corners whether it clips or not.
            if clipping.as_bool() || std::ptr::eq(&*layer, panel) {
                // SAFETY: `cornerRadius` is a documented `CALayer` property returning a `CGFloat`.
                let radius: f64 = unsafe { msg_send![&layer, cornerRadius] };
                clips.push(RoundedRect {
                    rect: bounds_in(&layer, root),
                    radius,
                });
            }
            if std::ptr::eq(&*layer, root) {
                break;
            }
            // SAFETY: `superlayer` is a documented `CALayer` property, a CALayer or nil.
            next = unsafe { msg_send![&layer, superlayer] };
        }
        Some(Self { color, clips })
    }
}

/// How far a frame may miss another one in points and still cover it.
const FRAME_ERROR: f64 = 0.01;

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

/// Every layer of the tree with a shadow, and its shadow opacity.
fn collect_shadows(layer: &CALayer, out: &mut Vec<(Retained<CALayer>, f32)>) {
    // SAFETY: this reads a documented `CALayer` property.
    let opacity: f32 = unsafe { msg_send![layer, shadowOpacity] };
    if opacity > 0.0 {
        out.push((layer.retain(), opacity));
    }
    // SAFETY: `sublayers` returns an NSArray of CALayer or nil.
    let sublayers: Option<Retained<NSArray<CALayer>>> = unsafe { msg_send![layer, sublayers] };
    if let Some(sublayers) = sublayers {
        for index in 0..sublayers.count() {
            collect_shadows(&sublayers.objectAtIndex(index), out);
        }
    }
}

/// Set each layer's shadow opacity to `value(original)`, without animating it.
fn set_shadows(layers: &[(Retained<CALayer>, f32)], value: impl Fn(f32) -> f32) {
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    for (layer, original) in layers {
        // SAFETY: `layer` is a live `CALayer` and the property takes a `float`.
        unsafe {
            let _: () = msg_send![&**layer, setShadowOpacity: value(*original)];
        }
    }
    CATransaction::commit();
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
            Layer(CALayer::layer()).render_in(&context, true);
        });
    }

    #[test]
    fn rendering_without_shadows_leaves_them_as_they_were() {
        objc2::rc::autoreleasepool(|_| {
            let root = CALayer::layer();
            let child = CALayer::layer();
            // SAFETY: `child` is a live `CALayer` taking a `float`.
            unsafe {
                let _: () = msg_send![&child, setShadowOpacity: 0.25f32];
            }
            root.addSublayer(&child);
            let pixels = Arc::new(Pixels::private(4 * 4 * 3));
            let context = coregraphics::Context::bitmap(&pixels, 4, 3).expect("bitmap context");
            Layer(root).render_in(&context, false);
            // SAFETY: `child` is a live `CALayer`.
            let shadow: f32 = unsafe { msg_send![&child, shadowOpacity] };
            assert_eq!(shadow, 0.25);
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

    /// A layer with a frame in its parent, a corner radius, `masksToBounds` and a gray background.
    fn panel_layer(frame: [f64; 4], radius: f64, gray: Option<[f64; 2]>) -> Retained<CALayer> {
        let layer = CALayer::layer();
        let [x, y, width, height] = frame;
        let frame = Rect {
            origin: Point { x, y },
            size: Size { width, height },
        };
        // SAFETY: `layer` is a live `CALayer` taking a `CGRect`.
        unsafe {
            let _: () = msg_send![&layer, setFrame: frame];
        }
        // SAFETY: `layer` is a live `CALayer` taking a `CGFloat`.
        unsafe {
            let _: () = msg_send![&layer, setCornerRadius: radius];
        }
        // SAFETY: `layer` is a live `CALayer` taking a `BOOL`.
        unsafe {
            let _: () = msg_send![&layer, setMasksToBounds: Bool::YES];
        }
        if let Some([gray, alpha]) = gray {
            layer.setBackgroundColor(Some(&CGColor::new_generic_rgb(gray, gray, gray, alpha)));
        }
        layer
    }

    /// The layers of a menu of 40x30 points: a clear root with round corners, a view with the panel, the labels with `filter`,
    /// and more labels.
    struct Menu {
        root: Retained<CALayer>,
        view: Retained<CALayer>,
        panel: Retained<CALayer>,
        labels: Retained<CALayer>,
    }

    impl Menu {
        fn new(filter: &str) -> Self {
            const WHOLE: [f64; 4] = [0.0, 0.0, 40.0, 30.0];
            let menu = Self {
                root: panel_layer(WHOLE, 6.0, None),
                view: panel_layer(WHOLE, 0.0, None),
                panel: panel_layer(WHOLE, 0.0, Some([0.5, 1.0])),
                labels: panel_layer([0.0, 5.0, 40.0, 20.0], 0.0, None),
            };
            // SAFETY: `labels` is a live `CALayer` taking an object.
            unsafe {
                let _: () =
                    msg_send![&menu.labels, setCompositingFilter: &*NSString::from_str(filter)];
            }
            menu.view.addSublayer(&menu.panel);
            menu.root.addSublayer(&menu.view);
            menu.root.addSublayer(&menu.labels);
            menu.root.addSublayer(&panel_layer(WHOLE, 0.0, None));
            menu
        }

        fn underlay(&self) -> Underlay {
            Layer(self.root.clone()).underlay()
        }
    }

    fn set_opacity(layer: &CALayer, opacity: f32) {
        // SAFETY: `layer` is a live `CALayer` taking a `float`.
        unsafe {
            let _: () = msg_send![layer, setOpacity: opacity];
        }
    }

    #[test]
    fn the_panel_under_plus_darker_labels_is_found_with_its_color_and_clips() {
        objc2::rc::autoreleasepool(|_| {
            let menu = Menu::new("plusD");
            // A solid layer that does not cover the labels, drawn later than the panel, is passed over.
            menu.view
                .addSublayer(&panel_layer([0.0, 0.0, 20.0, 30.0], 0.0, Some([0.1, 1.0])));
            let Underlay::Panel(panel) = menu.underlay() else {
                panic!("no panel: {:?}", menu.underlay())
            };
            assert_eq!(
                Some(&panel.color),
                menu.panel.backgroundColor().as_ref(),
                "the panel's own color"
            );
            let clips: Vec<_> = panel
                .clips
                .iter()
                .map(|clip| (clip.rect.size.width, clip.rect.size.height, clip.radius))
                .collect();
            assert_eq!(
                clips,
                [(40.0, 30.0, 0.0), (40.0, 30.0, 0.0), (40.0, 30.0, 6.0)]
            );
        });
    }

    #[test]
    fn no_panel_is_needed_without_visible_plus_darker_labels() {
        objc2::rc::autoreleasepool(|_| {
            for filter in ["plusL", "multiplyBlendMode"] {
                let underlay = Menu::new(filter).underlay();
                assert!(
                    matches!(underlay, Underlay::NotNeeded),
                    "{filter}: {underlay:?}"
                );
            }
            let hidden = Menu::new("plusD");
            // SAFETY: `labels` is a live `CALayer` taking a `BOOL`.
            unsafe {
                let _: () = msg_send![&hidden.labels, setHidden: Bool::YES];
            }
            assert!(matches!(hidden.underlay(), Underlay::NotNeeded));
            let clear = Menu::new("plusD");
            set_opacity(&clear.labels, 0.0);
            assert!(matches!(clear.underlay(), Underlay::NotNeeded));
        });
    }

    #[test]
    fn only_a_solid_panel_below_the_labels_counts() {
        objc2::rc::autoreleasepool(|_| {
            let missing = |what: &str, change: &dyn Fn(&Menu)| {
                let menu = Menu::new("plusD");
                change(&menu);
                let underlay = menu.underlay();
                assert!(
                    matches!(underlay, Underlay::Missing),
                    "{what}: {underlay:?}"
                );
            };
            missing("a translucent color", &|menu| {
                let color = CGColor::new_generic_rgb(0.5, 0.5, 0.5, 0.9);
                menu.panel.setBackgroundColor(Some(&color));
            });
            missing("a translucent panel", &|menu| set_opacity(&menu.panel, 0.5));
            missing("a panel in a translucent view", &|menu| {
                set_opacity(&menu.view, 0.5);
            });
            missing("no color", &|menu| menu.panel.setBackgroundColor(None));
            missing("a panel above the labels", &|menu| {
                menu.root.addSublayer(&menu.view);
            });
            missing("a masked panel", &|menu| {
                // SAFETY: `view` is a live `CALayer` taking a layer.
                unsafe {
                    let _: () = msg_send![&menu.view, setMask: &*CALayer::layer()];
                }
            });
        });
    }

    #[test]
    fn the_panel_fills_a_hole_and_leaves_the_corners_and_the_rest_alone() {
        use objc2_core_graphics::CGContext;

        objc2::rc::autoreleasepool(|_| {
            let menu = Menu::new("plusD");
            let Underlay::Panel(panel) = menu.underlay() else {
                panic!("no panel")
            };
            // Two pixels for each point.
            let (width, height) = (80, 60);
            let pixels = Arc::new(Pixels::private(width * height * 4));
            let context = coregraphics::Context::bitmap(&pixels, width, height).expect("bitmap");
            let rect = |x, y, width, height| Rect {
                origin: Point { x, y },
                size: Size { width, height },
            };
            let read = || {
                context.flush();
                let mut bytes = Vec::new();
                pixels.write_to(&mut bytes).expect("pixels");
                move |x: usize, y: usize| -> [u8; 4] { bytes.as_chunks().0[y * width + x] }
            };
            context.scale(sugarplum_models::PixelScale::new(2.0));
            let graphics = Some(context.graphics());
            // The panel as it should be drawn, red to tell it from the fill, with a hole that has a trace of a label.
            context.within(rect(0.0, 6.0, 40.0, 18.0), || {
                CGContext::set_rgb_fill_color(graphics, 1.0, 0.0, 0.0, 1.0);
                CGContext::fill_rect(graphics, rect(0.0, 0.0, 40.0, 30.0));
                CGContext::clear_rect(graphics, rect(10.0, 10.0, 20.0, 10.0));
                CGContext::set_rgb_fill_color(graphics, 0.0, 0.0, 0.0, 0.5);
                CGContext::fill_rect(graphics, rect(12.0, 12.0, 4.0, 4.0));
            });
            let before = read();
            assert_eq!((before(40, 30)[3], before(26, 30)[3]), (0, 128));

            panel.fill_behind(&context);
            let after = read();
            let [blue, green, red, alpha] = after(40, 30);
            assert_eq!((alpha, blue, green), (255, red, red));
            assert!((100..160).contains(&red), "the panel's gray: {red}");
            let label = after(26, 30);
            assert_eq!(label[3], 255);
            assert!(label[2] < red, "the label is gone: {label:?}");
            assert_eq!(after(4, 30), before(4, 30), "the panel was drawn over");
            for (x, y) in [(0, 0), (79, 0), (0, 59), (79, 59), (2, 1)] {
                assert_eq!(after(x, y), [0; 4], "corner {x},{y}");
            }
            assert_eq!(after(40, 1)[3], 255, "the edge between the corners");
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
            layer.render_in(&ctx1, true);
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
            layer.render_in(&ctx2, true);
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
