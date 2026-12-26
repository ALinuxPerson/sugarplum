//! The debug window list: every window in stacking order, as JSON.

use serde_json::{Value, json};

use crate::{Backings, Surface, SurfaceContent, WindowServer};

impl<B: Backings> WindowServer<B> {
    /// Every window front to back, as the debug window list: `{"count", "windows": [...]}` with, per window,
    /// `index` (0 is the front), `number`, `owner_pid`, `connection`, `level`, `tier`, `bounds` (x, y, w, h),
    /// `alpha`, `ordered_in` (the server maps it), `onscreen` (it is drawn), `tags` (the first 64 bits as hex),
    /// `title`, `menu_bar_image` and `surfaces`, the topmost first, with `id`, `bounds`, `ordered_in`, `opaque`,
    /// `resolution` and `content`. Windows that are not on screen follow those that are.
    pub fn window_list(&self) -> (Value, u32) {
        /// What a surface shows is the kind and the number: `["context", 7]`, or null for nothing.
        fn surface(surface: &Surface) -> Value {
            let content = match surface.state.content {
                SurfaceContent::None => Value::Null,
                SurfaceContent::Window(wid) => json!(["window", wid.0]),
                SurfaceContent::Display(display) => json!(["display", display.0]),
                SurfaceContent::LayerContext(context) => json!(["context", context.0]),
            };
            let bounds = surface.bounds;
            json!({
                "id": surface.id().0,
                "bounds": {
                    "x": bounds.origin.x,
                    "y": bounds.origin.y,
                    "w": bounds.size.width,
                    "h": bounds.size.height,
                },
                "ordered_in": surface.is_ordered_in(),
                "opaque": surface.state.opaque,
                "resolution": surface.state.resolution.get(),
                "content": content,
            })
        }

        let windows: Vec<Value> = self
            .stacking
            .listing(&self.windows)
            .into_iter()
            .enumerate()
            .map(|(index, (win, tier))| {
                let rect = win.rect();
                json!({
                    "index": index,
                    "number": win.wid().0,
                    "owner_pid": win.pid().0,
                    "connection": win.owner.0,
                    "level": i32::from(win.level),
                    "tier": tier,
                    "bounds": {
                        "x": rect.origin.x,
                        "y": rect.origin.y,
                        "w": rect.size.width,
                        "h": rect.size.height,
                    },
                    "alpha": win.alpha(),
                    "ordered_in": win.mapped,
                    "onscreen": tier != "off_screen",
                    "tags": format!("{:#x}", win.tags.low_u64()),
                    "title": win.title,
                    "menu_bar_image": self.is_bar_image(win),
                    "surfaces": win.surfaces().iter().map(surface).collect::<Vec<_>>(),
                })
            })
            .collect();
        let count = u32::try_from(windows.len()).unwrap_or(u32::MAX);
        (json!({ "count": count, "windows": windows }), count)
    }
}
