//! The routines about the menu bar: `SetMenuBars`, with which an app tells the server about its own, and the questions about
//! the bar and the display it is active on.
//!
//! The layout of `SetMenuBars` is from the disassembly of the client's `SLSSetMenuBars` and the server's stub in SkyLight
//! 20G1443, and agrees with the 42 samples of the Big Sur recordings, 32 of which have the array of bars. The other layouts
//! are from the server's stubs and agree with the recordings.
//!
//! `GetRevealedMenuBarBounds` and `SetActiveMenuBarDisplayIdentifier` are only in a fifth recording, `goal27-mig-menu3`, in
//! which Calculator's View menu is opened three times: their samples are from there.

#![forbid(unsafe_code)]

mod raw;
mod replies;
mod requests;

use color::{AlphaColor, Srgb};
use sugarplum_models::{DesktopLength, DisplayId, MenuBarTitle, SpaceId, WindowId};

pub use replies::*;
pub use requests::*;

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

#[cfg(test)]
mod tests;
