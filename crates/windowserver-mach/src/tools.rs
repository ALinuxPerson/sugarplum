//! What the harness's tools ask for: a screenshot, or the list of the windows. The answer goes to the connection that asked.
//! Asking makes a connection one of no process, whichever pid its message names, so a tool is never taken for an app.

use sugarplum_models::{ConnectionId, Pid, ScreenshotError, ScreenshotFlags, Seq};
use sugarplum_protocol::{Header, ServerMessage};
use sugarplum_windowserver_base::Backings;

use crate::{Delivery, MachWindowServer, Outgoing};

/// A screenshot request waiting for the renderer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenshotRequest {
    /// The connection that asked.
    client: ConnectionId,
    /// The process its message named.
    pid: Pid,
    /// Its request number.
    seq: Seq,
    /// The file name to write, already checked.
    pub name: String,
    /// What to capture.
    pub flags: ScreenshotFlags,
}

impl ScreenshotRequest {
    /// The answer: the image's width and height, or why there is none.
    pub const fn answer(
        &self,
        result: Result<(), ScreenshotError>,
        (width, height): (u32, u32),
    ) -> Delivery {
        let message = ServerMessage::Screenshot {
            seq: self.seq,
            result,
            width,
            height,
        };
        Delivery {
            to: self.client,
            pid: self.pid,
            message,
            payload: Vec::new(),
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
    /// The process its message named.
    pid: Pid,
    /// Its request number.
    seq: Seq,
    /// The file name to write, already checked.
    pub name: String,
    /// The list, as JSON text.
    pub json: String,
    /// How many windows it lists.
    pub count: u32,
}

impl WindowListRequest {
    /// The answer, once the file is written or could not be.
    pub const fn answer(&self, result: Result<(), ScreenshotError>) -> Delivery {
        let message = ServerMessage::WindowList {
            seq: self.seq,
            result,
            count: self.count,
        };
        Delivery {
            to: self.client,
            pid: self.pid,
            message,
            payload: Vec::new(),
        }
    }
}

/// Whether a file may have this name: 1 to 23 bytes of `[A-Za-z0-9._-]`, no leading `.`, ending in `extension`.
fn valid_name(name: &str, extension: &str) -> bool {
    (1..=23).contains(&name.len())
        && !name.starts_with('.')
        && name.ends_with(extension)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Ask the caller for a screenshot.
pub(crate) fn request_screenshot(
    client: ConnectionId,
    header: Header,
    name: String,
    flags: ScreenshotFlags,
) -> Outgoing {
    let mut fx = Outgoing::default();
    let request = ScreenshotRequest {
        client,
        pid: header.pid,
        seq: header.seq,
        name,
        flags,
    };
    if valid_name(&request.name, ".png") {
        fx.screenshots.push(request);
    } else {
        tracing::warn!(
            "screenshot failed name={:?} error=invalid name",
            request.name
        );
        fx.deliveries
            .push(request.answer(Err(ScreenshotError::Name), (0, 0)));
    }
    fx
}

impl<B: Backings> MachWindowServer<B> {
    /// Ask the caller to write the window list.
    pub(crate) fn request_window_list(
        &self,
        client: ConnectionId,
        header: Header,
        name: String,
    ) -> Outgoing {
        let mut fx = Outgoing::default();
        let mut request = WindowListRequest {
            client,
            pid: header.pid,
            seq: header.seq,
            name,
            json: String::new(),
            count: 0,
        };
        if valid_name(&request.name, ".json") {
            let (list, count) = self.server.window_list();
            request.json = list.to_string();
            request.count = count;
            fx.window_lists.push(request);
        } else {
            tracing::warn!(
                "window list failed name={:?} error=invalid name",
                request.name
            );
            fx.deliveries
                .push(request.answer(Err(ScreenshotError::Name)));
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::valid_name;

    #[test]
    fn plain_names_with_the_extension_are_accepted() {
        for name in ["a.png", "desktop-1_after.png", "123456789012345678.png"] {
            assert!(valid_name(name, ".png"), "{name}");
        }
        assert!(valid_name("list-1_after.json", ".json"));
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
            assert!(!valid_name(name, ".png"), "{name}");
        }
        assert!(!valid_name("a.png", ".json"));
    }

    #[test]
    fn a_name_has_at_most_23_bytes() {
        assert!(valid_name(&format!("{}.png", "a".repeat(19)), ".png"));
        assert!(!valid_name(&format!("{}.png", "a".repeat(20)), ".png"));
    }
}
