//! What an app tells WindowServer about its menu bar (`SLSSetMenuBars`).

use color::Rgba8;

use crate::{DesktopLength, WindowId};

/// The height of the menu bar, in desktop points.
pub const MENU_BAR_HEIGHT: u32 = 24;

/// The unit of a menu bar's own coordinates: points with the origin at the bar's top left corner.
#[derive(Clone, Copy, Debug)]
pub enum MenuBarLocal {}

/// Where a title is on the menu bar, in fractional points. `CGRectNull`, which has an infinite origin, for none.
pub type MenuBarTitle = euclid::Rect<f64, MenuBarLocal>;

/// A rectangle in menu bar points, from the bar's top left corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MenuBarRect {
    /// The left edge.
    pub x: f32,
    /// The top edge.
    pub y: f32,
    /// The extent to the right.
    pub width: f32,
    /// The extent down.
    pub height: f32,
}

/// One menu bar as its app described it. A key the app did not send is zero or `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MenuBarRecord {
    /// `menuBarImageWindow`: the app's window holding the titles. [`WindowId::NONE`] if absent.
    pub image_window: WindowId,
    /// `menuBarInactiveImageWindow`. [`WindowId::NONE`] if absent.
    pub inactive_image_window: WindowId,
    /// `menuBarStatusBarAvailableSpace`: the points of the bar's right end the app leaves free.
    pub available_space: Option<DesktopLength>,
    /// `menuBarFlags`.
    pub flags: u32,
    /// `kSLMenuBarIsRevealedKey`.
    pub revealed: bool,
    /// The first of `menuBarMenuTitlesArray`: the highlighted title, `None` when no menu is open.
    pub highlight: Option<MenuBarRect>,
    /// `menuBarTitleMaterialTintColor`, from the attributes.
    pub tint: Option<Rgba8>,
    /// `kSLSMenuBarReduceTransparency`, from the attributes.
    pub reduce_transparency: bool,
    /// `kSLSMenuBarIncreasedContrast`, from the attributes.
    pub increased_contrast: bool,
    /// `menuBarRTL`, from the attributes.
    pub rtl: bool,
}
