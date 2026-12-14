use sugarplum_models::{Pid, ScreenshotFlags, Seq};

/// A screenshot request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    /// Who asked.
    pub pid: Pid,
    /// Their request number.
    pub seq: Seq,
    /// The file name to write, already checked.
    pub name: String,
    /// What to capture.
    pub flags: ScreenshotFlags,
}

impl ScreenshotRequest {
    /// Whether to draw the cursor.
    pub const fn wants_cursor(&self) -> bool {
        self.flags.contains(ScreenshotFlags::CURSOR)
    }

    /// Whether to capture the scanout buffer instead of the desktop.
    pub const fn wants_output(&self) -> bool {
        self.flags.contains(ScreenshotFlags::OUTPUT)
    }
}

/// 1 to 23 bytes of `[A-Za-z0-9._-]`, no leading `.`, ending in `.png`.
pub(crate) fn valid_name(name: &str) -> bool {
    (1..=23).contains(&name.len())
        && !name.starts_with('.')
        && name.ends_with(".png")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_png_names() {
        assert!(valid_name("a.png"));
        assert!(valid_name("desktop-1_after.png"));
        assert!(valid_name("123456789012345678.png")); // 22 bytes
    }

    #[test]
    fn rejects_bad_names() {
        assert!(!valid_name(""));
        assert!(!valid_name(".png"));
        assert!(!valid_name(".hidden.png"));
        assert!(!valid_name("noext"));
        assert!(!valid_name("a.PNG"));
        assert!(!valid_name("a b.png"));
        assert!(!valid_name("../x.png"));
        assert!(!valid_name("dir/x.png"));
        assert!(!valid_name("ünï.png"));
        assert!(!valid_name("123456789012345678901.png")); // 25 bytes
    }

    #[test]
    fn name_length_limit_is_23_bytes() {
        assert!(valid_name(&format!("{}.png", "a".repeat(19))));
        assert!(!valid_name(&format!("{}.png", "a".repeat(20))));
    }
}
