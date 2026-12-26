//! `SetMenuBars`: what an app tells the server about its menu bar.
//!
//! The layout is from the disassembly of the client's `SLSSetMenuBars` and the server's stub in SkyLight 20G1443, and
//! agrees with the 42 samples of the Big Sur recordings, 32 of which have the array of bars.

#![forbid(unsafe_code)]

mod raw;

use color::{AlphaColor, Srgb};
use sugarplum_models::{
    DesktopLength, DisplayId, MenuBarRecord, MenuBarRect, MenuBarTitle, SpaceId, WindowId,
};

/// `SetMenuBars` (29490): the app's menu bars.
///
/// - **Client:** `SLSSetMenuBars`.
/// - **Request:** 112 bytes, complex: one out-of-line array of 116-byte bars, then the NDR record, the number of bars
///   and the attributes.
/// - **Reply:** none.
/// - **Samples:** 42, of which 32 have the array of bars.
#[derive(Clone, Debug, PartialEq)]
pub struct SetMenuBars {
    /// The bars: one in every sample.
    pub bars: Vec<MenuBar>,
    /// What applies to all of them.
    pub attributes: MenuBarAttributes,
}

/// One bar of [`SetMenuBars`]. A window that the app did not name is [`WindowId::NONE`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBar {
    /// `menuBarImageWindow` and its variants.
    pub image: MenuBarImage,
    /// `menuBarInactiveImageWindow` and its variants.
    pub inactive_image: MenuBarImage,
    /// `menuBarFlags`: 2 in every sample.
    pub flags: u32,
    /// `menuBarDisplayID`.
    pub display: DisplayId,
    /// `menuBarSpaceID`, 0 if absent.
    pub space: SpaceId,
    /// `menuBarReveal`, or 1 or 0 for `kSLMenuBarIsRevealedKey`.
    pub reveal: f32,
    /// `kSLMenuBarRevealDurationKey`, as sent. Its unit is not established: it is 0 in every sample.
    pub reveal_duration: f32,
    /// `menuBarStatusBarAvailableSpace`, `None` if absent, which is -1 on the wire. Any other number is as sent.
    pub available_space: Option<DesktopLength>,
    /// The highlighted titles, as sent; `CGRectNull` for none. The client fills the second only when there are exactly two.
    pub titles: [MenuBarTitle; 2],
}

/// The windows that hold a bar's titles.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuBarImage {
    /// The window.
    pub window: WindowId,
    /// `kSLMenuBarImageWindowLight`.
    pub light: WindowId,
    /// `kSLMenuBarImageWindowDark`.
    pub dark: WindowId,
}

/// The attributes of [`SetMenuBars`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuBarAttributes {
    /// `menuBarFullScreenFillWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_fill_window: WindowId,
    /// `menuBarFullScreenAppleWindow`, [`WindowId::NONE`] if absent.
    pub full_screen_apple_window: WindowId,
    /// `menuBarFilter`, 0 for none.
    pub filter: u32,
    /// `menuBarActiveMaterial`, -1 for none.
    pub active_material: i32,
    /// `menuBarInactiveMaterial`, -1 for none.
    pub inactive_material: i32,
    /// `menuBarTitleMaterial`, -1 for none.
    pub title_material: i32,
    /// `menuBarTitleMaterialTintColor`, all 0 if the app gave no color.
    pub title_tint: AlphaColor<Srgb>,
    /// `kSLSMenuBarHasHiddenUserspaceBarKey`.
    pub hidden_userspace_bar: bool,
    /// `menuBarRTL`.
    pub rtl: bool,
    /// `kSLSMenuBarIncreasedContrast`.
    pub increased_contrast: bool,
    /// `kSLSMenuBarReduceTransparency`.
    pub reduce_transparency: bool,
}

impl SetMenuBars {
    /// The bar as the server keeps it: the first one, as there is one display, and the attributes.
    ///
    /// Nothing uses the light and dark windows, the full screen windows, the materials, the filter, the display, the Space,
    /// the reveal duration, the second title or the hidden bar flag yet.
    #[must_use]
    pub fn record(&self) -> MenuBarRecord {
        // All 0 is no color.
        let title_tint = self.attributes.title_tint;
        let tint = (title_tint.components != [0.0; 4]).then(|| title_tint.to_rgba8());
        let attributes = MenuBarRecord {
            tint,
            reduce_transparency: self.attributes.reduce_transparency,
            increased_contrast: self.attributes.increased_contrast,
            rtl: self.attributes.rtl,
            ..MenuBarRecord::default()
        };
        let Some(bar) = self.bars.first() else {
            return attributes;
        };
        let MenuBarTitle { origin, size } = bar.titles[0];
        let [x, y, width, height] =
            [origin.x, origin.y, size.width, size.height].map(|value| value as f32);
        // `CGRectNull` has an infinite origin. Checked as `f32`, which a large `f64` overflows.
        let highlight = [x, y, width, height]
            .iter()
            .all(|value| value.is_finite())
            .then_some(MenuBarRect {
                x,
                y,
                width,
                height,
            });
        MenuBarRecord {
            image_window: bar.image.window,
            inactive_image_window: bar.inactive_image.window,
            available_space: bar.available_space.filter(|space| space.get() >= 0),
            flags: bar.flags,
            revealed: bar.reveal != 0.0,
            highlight,
            ..attributes
        }
    }
}
