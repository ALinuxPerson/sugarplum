//! How a window is drawn: its alpha, fades, opacity and transforms.

use std::time::Duration;

use sugarplum_models::TransformPlacement;
use sugarplum_protocol::FadeProperty;

use crate::{Backings, TransformError, WindowKey, WindowServer, WindowTransform};

impl<B: Backings> WindowServer<B> {
    /// Set how opaque a window is, from 0 to 1, over `duration` or at once if that is zero. Returns whether the screen changed;
    /// [`Self::fading`] says whether it will. A number that is not one changes nothing.
    pub fn set_window_alpha(&mut self, key: WindowKey, alpha: f32, duration: Duration) -> bool {
        let Some(win) = self.windows.get_mut(key).filter(|_| !alpha.is_nan()) else {
            return false;
        };
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            alpha,
            ?duration,
            "window alpha"
        );
        win.set_alpha(alpha, duration)
    }

    /// Set one of the transforms a window is drawn with, or remove it with an identity. The window's frame does not change:
    /// events, moves and the window lists go by it as before. Returns whether the screen changed.
    ///
    /// # Errors
    ///
    /// Returns [`TransformError`], and changes nothing, for a transform that has no inverse or one more than a window may have.
    pub fn set_window_transform(
        &mut self,
        key: WindowKey,
        placement: TransformPlacement,
        transform: WindowTransform,
    ) -> Result<bool, TransformError> {
        let Some(win) = self.windows.get_mut(key) else {
            return Ok(false);
        };
        let changed = win.transforms.set(placement, transform)?;
        let drawn = win.transforms.picture(win.rect).is_some();
        tracing::debug!(
            pid = key.0.0,
            wid = key.1.0,
            placement = format_args!("{:#x}", placement.0),
            options = transform.options,
            matrix = ?transform.transform.to_array(),
            drawn,
            "window transform"
        );
        Ok(changed)
    }

    /// Set how a window goes when it is ordered out.
    pub(super) fn set_fade(&mut self, key: WindowKey, property: FadeProperty) -> bool {
        if let Some(win) = self.windows.get_mut(key) {
            match property {
                FadeProperty::OnOrderOut(on) => win.fade_on_order_out = on,
                FadeProperty::Duration(duration) => win.fade_duration = duration,
            }
        }
        false
    }

    /// Keep whether an app says that a window is opaque.
    pub(super) fn set_opacity(&mut self, key: WindowKey, opaque: bool) -> bool {
        if let Some(win) = self.windows.get_mut(key) {
            win.opaque = opaque;
        }
        false
    }
}
