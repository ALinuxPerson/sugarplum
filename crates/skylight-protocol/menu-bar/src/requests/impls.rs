//! The menu bar that a [`SetMenuBars`] describes, as the server keeps it.

use sugarplum_models::{MenuBarRecord, MenuBarRect, MenuBarTitle};

use super::SetMenuBars;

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
