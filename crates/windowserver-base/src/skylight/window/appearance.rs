//! How a window looks: its opacity, resolution, color space and shadow.

use sugarplum_models::PixelScale;
use sugarplum_skylight_protocol::replies::WordsReply;
use sugarplum_skylight_protocol::window::{
    GetWindowColorProfile, GetWindowColorProfileReply, GetWindowDepth, GetWindowHasAlpha,
    GetWindowResolution, ResolutionReply, SetWindowColorProfile, SetWindowHasAlpha,
    SetWindowHasKeyAppearance, SetWindowHasMainAppearance, SetWindowListAlpha, SetWindowResolution,
    SetWindowShadowParametersWithStretch, WindowSetActiveShadowLegacy, WindowSetShadowProperties,
};

use crate::limits::MAX_BLOB_BYTES;
use crate::scene::DEFAULT_COLOR_SPACE;
use crate::skylight::handler::{Answer, Cx};
use crate::skylight::window::handler::{WindowHandler, on_window, stored};
use crate::{Backings, Window, WindowKey};

impl WindowHandler for SetWindowListAlpha {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        match self.duration.time() {
            Some(duration) if !self.alpha.is_nan() => {
                cx.fx.redraw |= cx.server.scene.set_window_alpha(key, self.alpha, duration);
            }
            _ => peer_warn!(
                cx.server,
                cx.client,
                "window alpha",
                cid = cx.client.0,
                pid = cx.pid.0,
                wid = self.wid.0,
                alpha = self.alpha,
                duration_secs = self.duration.as_sent(),
                "window alpha refused: the opacity or the duration is no usable number"
            ),
        }
        Ok(())
    }
}

impl WindowHandler for SetWindowResolution {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.set_window_resolution(key, self.resolution, cx.fx);
        cx.server.tell_clients(cx.fx);
        Ok(())
    }
}

impl WindowHandler for GetWindowResolution {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let resolution = win.map_or_else(|| PixelScale::new(1.0), Window::resolution);
        Ok(ResolutionReply { resolution })
    }
}

impl WindowHandler for SetWindowHasAlpha {
    on_window!(Change, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        cx.server.scene.set_window_opaque(key, !self.has_alpha);
        Ok(())
    }
}

impl WindowHandler for GetWindowHasAlpha {
    on_window!(Read, Answered);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(cx.server.window(key).is_some_and(Window::has_alpha))
    }
}

/// Provisional: 4 in 12 of 12 recorded replies.
impl WindowHandler for GetWindowDepth {
    on_window!(Read, Provisional);

    fn handle<B: Backings>(self, _: WindowKey, _: &mut Cx<'_, B>) -> Answer<Self> {
        Ok(WordsReply::new([4]))
    }
}

impl WindowHandler for GetWindowColorProfile {
    on_window!(Read, Stored);

    fn handle<B: Backings>(self, key: WindowKey, cx: &mut Cx<'_, B>) -> Answer<Self> {
        let win = cx.server.window(key);
        let color_space = win.map_or(DEFAULT_COLOR_SPACE, |win| win.attributes.color_space);
        Ok(GetWindowColorProfileReply { color_space })
    }
}

stored! {
    WindowSetShadowProperties => |held, sent| held.shadow_properties = sent.plist,
        limit (sent.plist.len() > MAX_BLOB_BYTES).then_some("shadow properties bytes");
    SetWindowColorProfile => |held, sent| held.color_space = sent.color_space;
    SetWindowShadowParametersWithStretch => |held, sent| held.shadow_parameters =
        [sent.w0, sent.w1, sent.w2, sent.w3, sent.w4, sent.w5, sent.w6];
    WindowSetActiveShadowLegacy => |held, sent| held.active_shadow = sent.active;
    SetWindowHasKeyAppearance => |held, sent| held.key_appearance = sent.key;
    SetWindowHasMainAppearance => |held, sent| held.main_appearance = sent.main;
}
