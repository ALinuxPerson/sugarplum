//! The debug window list: every window in stacking order, as JSON for `OP_WINDOW_LIST`.

use serde_json::{Value, json};
use sugarplum_models::{Pid, Seq};

use crate::{Backings, Surface, SurfaceContent, WindowServer};

/// A window list request: the JSON is built, the file is the caller's to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowListRequest {
    /// Who asked.
    pub pid: Pid,
    /// Their request number.
    pub seq: Seq,
    /// The file name to write, already checked.
    pub name: String,
    /// The list, as JSON text.
    pub json: String,
    /// How many windows it lists.
    pub count: u32,
}

/// 1 to 23 bytes of `[A-Za-z0-9._-]`, no leading `.`, ending in `.json`.
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=23).contains(&name.len())
        && !name.starts_with('.')
        && name.ends_with(".json")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_json_names() {
        assert!(valid_name("w.json"));
        assert!(valid_name("list-1_after.json"));
        assert!(!valid_name("a.png"));
        assert!(!valid_name(".w.json"));
        assert!(!valid_name("../w.json"));
        assert!(!valid_name("a b.json"));
        assert!(!valid_name(&format!("{}.json", "a".repeat(19))));
    }
}
