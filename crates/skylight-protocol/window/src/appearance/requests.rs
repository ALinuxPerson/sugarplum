//! The requests about the look of a window.

use sugarplum_models::{ColorSpaceId, PixelScale, WindowId};
use sugarplum_skylight_protocol_base::body::OutOfLine;
use sugarplum_skylight_protocol_base::formats::plist::Plist;
use sugarplum_skylight_protocol_base::replies::WordsReply;
use sugarplum_skylight_protocol_base::request;

use super::{FadeTime, GetWindowColorProfileReply, ResolutionReply};

request! {
    /// `SetWindowResolution` (29479): a window's backing scale.
    ///
    /// - **Client:** `SLSSetWindowResolution`, which takes an `f64`.
    /// - **Request:** the scale is an `f32` on the wire.
    /// - **Reply:** none.
    /// - **Samples:** 80, all of scale 1.0.
    #[derive(Copy)]
    SetWindowResolution = 29479 -> () {
        /// The window.
        wid: WindowId,
        /// Backing pixels per point.
        resolution: PixelScale,
    }
}

request! {
    /// `GetWindowResolution` (29480): a window's backing scale.
    ///
    /// - **Reply:** [`ResolutionReply`](super::ResolutionReply).
    /// - **Samples:** 40.
    #[derive(Copy)]
    GetWindowResolution = 29480 -> ResolutionReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowHasAlpha` (29261): whether a window has an alpha channel.
    ///
    /// - **Client:** `SLSSetWindowOpacity`, which takes the opposite.
    /// - **Reply:** none.
    /// - **Samples:** 8, all with the flag 1.
    #[derive(Copy)]
    SetWindowHasAlpha = 29261 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it has an alpha channel.
        has_alpha: bool,
    }
}

request! {
    /// `GetWindowHasAlpha` (29262): whether a window has an alpha channel, as [`SetWindowHasAlpha`] sets it.
    ///
    /// - **Reply:** a boolean.
    /// - **Samples:** 48. The stub does not write the other bytes of the boolean's word: `aaaaaa00` and `aaaaaa01` were
    ///   recorded.
    #[derive(Copy)]
    GetWindowHasAlpha = 29262 -> bool {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `GetWindowDepth` (29222): the depth of a window's backing.
    ///
    /// - **Reply:** [`WordsReply`](sugarplum_skylight_protocol_base::replies::WordsReply) of one word, the depth.
    /// - **Samples:** 48, and the word is 4 in all.
    ///
    /// The unit is not understood: bytes per pixel is the guess that fits a 32-bit backing.
    #[derive(Copy)]
    GetWindowDepth = 29222 -> WordsReply<Self, 1> {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowListAlpha` (29241): set how opaque a window is, at once or with a fade.
    ///
    /// - **Reply:** none, in our runs.
    /// - **Samples:** none; the layout is from the stub.
    #[derive(Copy)]
    SetWindowListAlpha = 29241 -> () {
        /// The window.
        wid: WindowId,
        /// The opacity from 0 to 1. The server clamps it.
        alpha: f32,
        /// How long the fade from the current opacity takes. Zero ends a fade and changes it at once.
        duration: FadeTime,
    }
}

request! {
    /// `SetWindowColorProfile` (29452): the color space of a window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8, all of `0x7ba06ee3`.
    ///
    /// The identifier is the number `CGColorSpaceGetIdentifier` gives.
    #[derive(Copy)]
    SetWindowColorProfile = 29452 -> () {
        /// The window.
        wid: WindowId,
        /// The color space's identifier.
        color_space: ColorSpaceId,
    }
}

request! {
    /// `GetWindowColorProfile` (29453): the color space of a window.
    ///
    /// - **Reply:** [`GetWindowColorProfileReply`](super::GetWindowColorProfileReply).
    /// - **Samples:** 32, and the identifier is `0xdf7d28d9` in all: the Big Sur VM's default, which `CreateWindow`'s
    ///   reply also carries.
    #[derive(Copy)]
    GetWindowColorProfile = 29453 -> GetWindowColorProfileReply {
        /// The window.
        wid: WindowId,
    }
}

request! {
    /// `SetWindowShadowParametersWithStretch` (29450): set the parameters of a window's shadow.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 8. The seven words are 0 but for the last, which is 4.
    ///
    /// Stored as sent.
    #[derive(Copy)]
    SetWindowShadowParametersWithStretch = 29450 -> () {
        /// The window.
        wid: WindowId,
        /// Not understood, 0 in the samples.
        w0: u32,
        /// Not understood, 0 in the samples.
        w1: u32,
        /// Not understood, 0 in the samples.
        w2: u32,
        /// Not understood, 0 in the samples.
        w3: u32,
        /// Not understood, 0 in the samples.
        w4: u32,
        /// Not understood, 0 in the samples.
        w5: u32,
        /// Not understood, 4 in the samples.
        w6: u32,
    }
}

request! {
    /// `WindowSetActiveShadowLegacy` (29644): choose a window's active or inactive shadow, by its name.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 68.
    ///
    /// Stored.
    #[derive(Copy)]
    WindowSetActiveShadowLegacy = 29644 -> () {
        /// The window.
        wid: WindowId,
        /// The flag. Not understood beyond the routine's name.
        active: bool,
    }
}

request! {
    /// `SetWindowHasKeyAppearance` (29378): whether a window draws as the key window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 60.
    ///
    /// Stored.
    #[derive(Copy)]
    SetWindowHasKeyAppearance = 29378 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the key window.
        key: bool,
    }
}

request! {
    /// `SetWindowHasMainAppearance` (29379): whether a window draws as the main window.
    ///
    /// - **Reply:** none.
    /// - **Samples:** 48.
    ///
    /// Stored.
    #[derive(Copy)]
    SetWindowHasMainAppearance = 29379 -> () {
        /// The window.
        wid: WindowId,
        /// Whether it draws as the main window.
        main: bool,
    }
}

request! {
    /// `WindowSetShadowProperties` (29224): a window's shadow properties.
    ///
    /// - **Request:** complex, one out-of-line region that is a binary plist: the window and the plist's byte count.
    /// - **Reply:** none.
    /// - **Samples:** 32.
    ///
    /// Stored as sent.
    #[derive(Eq)]
    WindowSetShadowProperties = 29224 -> () {
        /// The window.
        wid: WindowId,
        /// The properties.
        plist: Plist as OutOfLine,
    }
}
