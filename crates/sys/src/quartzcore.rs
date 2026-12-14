//! `CAContext`, its layer tree and software rendering.

use objc2::encode::{Encoding, RefEncode};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};

use crate::coregraphics;
use crate::darwin::Raw;

#[cfg(feature = "link-frameworks")]
#[link(name = "QuartzCore", kind = "framework")]
unsafe extern "C" {}

/// CoreGraphics' opaque context, declared so objc2 can encode a `CGContextRef`.
#[repr(C)]
struct CGContext {
    _opaque: [u8; 0],
}

// SAFETY: this is the encoding of `CGContextRef` in Objective-C method signatures.
unsafe impl RefEncode for CGContext {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGContext", &[]));
}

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

    /// Find the live context with this `contextId` among `+[CAContext allContexts]`.
    pub fn find(context_id: u32) -> Option<Self> {
        let class = AnyClass::get(c"CAContext")?;
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: `allContexts` returns an NSArray of CAContext.
            let all: *mut AnyObject = unsafe { msg_send![class, allContexts] };
            if all.is_null() {
                return None;
            }
            // SAFETY: NSArray answers `count`.
            let count: usize = unsafe { msg_send![all, count] };
            (0..count).find_map(|index| {
                // SAFETY: the index is in bounds.
                let context: *mut AnyObject = unsafe { msg_send![all, objectAtIndex: index] };
                if context.is_null() {
                    return None;
                }
                // SAFETY: a CAContext answers `contextId` with a u32.
                let found: u32 = unsafe { msg_send![context, contextId] };
                // SAFETY: the array holds the context, so it is live here.
                (found == context_id)
                    .then(|| unsafe { Self::retain(context.cast()) })
                    .flatten()
            })
        })
    }

    /// The root layer, if the context has one.
    pub fn layer(&self) -> Option<Layer> {
        // SAFETY: a CAContext's `layer` returns a CALayer or nil.
        let layer: Option<Retained<AnyObject>> = unsafe { msg_send![&*self.0, layer] };
        layer.map(Layer)
    }
}

/// A retained `CALayer`.
pub struct Layer(Retained<AnyObject>);

impl Layer {
    /// Draw the layer tree into `context` with `renderInContext:`.
    pub fn render_in(&self, context: &coregraphics::Context) {
        let graph = context.raw().cast::<CGContext>();
        // SAFETY: the receiver is a CALayer and `graph` a live CGContextRef.
        let () = unsafe { msg_send![&*self.0, renderInContext: graph] };
    }
}

/// Send pending CoreAnimation changes, if QuartzCore is loaded.
pub fn flush_transaction() {
    if let Some(transaction) = AnyClass::get(c"CATransaction") {
        // SAFETY: `+[CATransaction flush]` takes and returns nothing.
        let () = unsafe { msg_send![transaction, flush] };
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
        let context = coregraphics::Context::bitmap(&pixels, 4, 3)
            .expect("CoreGraphics")
            .expect("bitmap context");
        let class = AnyClass::get(c"CALayer").expect("CALayer");
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: `+[CALayer layer]` returns a new layer.
            let layer: Option<Retained<AnyObject>> = unsafe { msg_send![class, layer] };
            // objc2 checks the argument encoding against QuartzCore's in debug builds.
            Layer(layer.expect("layer")).render_in(&context);
        });
    }
}
