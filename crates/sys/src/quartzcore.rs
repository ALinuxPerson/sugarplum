//! `CAContext`, its layer tree and software rendering.

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::NSArray;
use objc2_quartz_core::{CALayer, CATransaction};

use crate::coregraphics;
use crate::darwin::Raw;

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
            let all: Option<Retained<NSArray<AnyObject>>> =
                unsafe { msg_send![class, allContexts] };
            let all = all?;
            (0..all.count()).find_map(|index| {
                let context = all.objectAtIndex(index);
                // SAFETY: a CAContext answers `contextId` with a u32.
                let found: u32 = unsafe { msg_send![&context, contextId] };
                (found == context_id).then_some(Self(context))
            })
        })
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
    pub fn render_in(&self, context: &coregraphics::Context) {
        self.0.renderInContext(context.graphics());
    }
}

/// Send pending CoreAnimation changes if QuartzCore is loaded.
pub fn flush_transaction() {
    if AnyClass::get(c"CATransaction").is_some() {
        CATransaction::flush();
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
}
