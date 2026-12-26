//! What the harness's tools ask for: a screenshot, or the list of the windows. The answer goes to the connection that asked.
//! Asking binds the connection to no process, so a tool is never taken for an app.

use sugarplum_models::{ConnectionId, PixelSize, ScreenshotError, ScreenshotFlags};
use sugarplum_protocol::ServerMessage;
use sugarplum_windowserver_base::Backings;

use crate::{Delivery, MachWindowServer, Outgoing};

/// A screenshot request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    /// The connection that asked.
    client: ConnectionId,
    /// The file name to write, already checked.
    pub name: String,
    /// What to capture.
    pub flags: ScreenshotFlags,
}

impl ScreenshotRequest {
    /// The answer: the size of the image that was written, or why there is none.
    pub const fn answer(&self, result: Result<PixelSize, ScreenshotError>) -> Delivery {
        Delivery {
            to: self.client,
            message: ServerMessage::Screenshot(result),
        }
    }

    /// Whether to draw the cursor.
    pub const fn wants_cursor(&self) -> bool {
        self.flags.contains(ScreenshotFlags::CURSOR)
    }

    /// Whether to capture the scanout buffer instead of the desktop.
    pub const fn wants_output(&self) -> bool {
        self.flags.contains(ScreenshotFlags::OUTPUT)
    }
}

/// A window list request: the JSON is built, the file is the caller's to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowListRequest {
    /// The connection that asked.
    client: ConnectionId,
    /// The file name to write, already checked.
    pub name: String,
    /// The list, as JSON text.
    pub json: String,
    /// How many windows it lists.
    pub count: u32,
}

impl WindowListRequest {
    /// The answer, once the file is written or could not be.
    pub fn answer(&self, result: Result<(), ScreenshotError>) -> Delivery {
        Delivery {
            to: self.client,
            message: ServerMessage::WindowList(result.map(|()| self.count)),
        }
    }
}

/// The longest file name, in bytes: a Linux file system's limit.
const MAX_NAME_BYTES: usize = 255;

/// Whether a tool may have a file written under this name: up to 255 bytes of `[A-Za-z0-9._-]`, no leading `.`, ending in
/// `extension`.
pub fn is_valid_name(name: &str, extension: &str) -> bool {
    name.len() <= MAX_NAME_BYTES
        && !name.starts_with('.')
        && name.ends_with(extension)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Ask the caller for a screenshot.
pub(crate) fn request_screenshot(
    client: ConnectionId,
    name: String,
    flags: ScreenshotFlags,
) -> Outgoing {
    let mut fx = Outgoing::default();
    let request = ScreenshotRequest {
        client,
        name,
        flags,
    };
    if is_valid_name(&request.name, ".png") {
        fx.screenshots.push(request);
    } else {
        tracing::warn!(
            bytes = request.name.len(),
            "screenshot refused: invalid name"
        );
        fx.deliveries
            .push(request.answer(Err(ScreenshotError::Name)));
    }
    fx
}

impl<B: Backings> MachWindowServer<B> {
    /// Ask the caller to write the window list.
    pub(crate) fn request_window_list(&self, client: ConnectionId, name: String) -> Outgoing {
        let mut fx = Outgoing::default();
        let mut request = WindowListRequest {
            client,
            name,
            json: String::new(),
            count: 0,
        };
        if is_valid_name(&request.name, ".json") {
            let (list, count) = self.server.window_list();
            request.json = list.to_string();
            request.count = count;
            fx.window_lists.push(request);
        } else {
            tracing::warn!(
                bytes = request.name.len(),
                "window list refused: invalid name"
            );
            fx.deliveries
                .push(request.answer(Err(ScreenshotError::Name)));
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_NAME_BYTES, is_valid_name};

    #[test]
    fn plain_names_with_the_extension_are_accepted() {
        for name in ["a.png", "desktop-1_after.png", "123456789012345678.png"] {
            assert!(is_valid_name(name, ".png"), "{name}");
        }
        assert!(is_valid_name("list-1_after.json", ".json"));
    }

    #[test]
    fn other_names_are_refused() {
        for name in [
            "",
            ".png",
            ".hidden.png",
            "noext",
            "a.PNG",
            "a b.png",
            "../x.png",
            "dir/x.png",
            "ünï.png",
            "a.json",
        ] {
            assert!(!is_valid_name(name, ".png"), "{name}");
        }
        assert!(!is_valid_name("a.png", ".json"));
    }

    #[test]
    fn a_name_has_at_most_as_many_bytes_as_a_file_name() {
        let named = |bytes: usize| format!("{}.png", "a".repeat(bytes - 4));
        assert!(is_valid_name(&named(MAX_NAME_BYTES), ".png"));
        assert!(!is_valid_name(&named(MAX_NAME_BYTES + 1), ".png"));
    }
}
