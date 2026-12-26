//! How a window is drawn: its alpha, fades, opacity and transforms.

use std::time::Duration;

use sugarplum_models::TransformPlacement;

use crate::{Backings, TransformError, WindowKey, WindowServer, WindowTransform};

impl<B: Backings> WindowServer<B> {
    /// Set how opaque a window is, from 0 to 1, over `duration` or at once if that is zero. Returns whether the screen changed;
    /// [`Self::fading`] says whether it will. A number that is not one changes nothing.
    pub(crate) fn set_window_alpha(
        &mut self,
        key: WindowKey,
        alpha: f32,
        duration: Duration,
    ) -> bool {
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
    pub(crate) fn set_window_transform(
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

    /// Set whether a window fades out when it is ordered out, over the time of [`Self::set_fade_duration`].
    pub(crate) fn set_fade_on_order_out(&mut self, key: WindowKey, fades: bool) {
        if let Some(win) = self.windows.get_mut(key) {
            win.fade_on_order_out = fades;
        }
    }

    /// Set how long a window takes to fade out when it is ordered out.
    pub(crate) fn set_fade_duration(&mut self, key: WindowKey, duration: Duration) {
        if let Some(win) = self.windows.get_mut(key) {
            win.fade_duration = duration;
        }
    }

    /// Keep whether an app says that a window is opaque.
    pub(crate) fn set_window_opaque(&mut self, key: WindowKey, opaque: bool) {
        if let Some(win) = self.windows.get_mut(key) {
            win.opaque = opaque;
        }
    }
}
