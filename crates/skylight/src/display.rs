//! Virtual display exposed to the Big Sur windowing frameworks.

#[cfg(target_os = "macos")]
use std::sync::{Mutex, Once};
use sugarplum_models::DisplayConfig;
use sugarplum_models::display::BYTES_PER_PIXEL;
#[cfg(target_os = "macos")]
use sugarplum_models::{DockOrientation, DockReason};
#[cfg(target_os = "macos")]
use sugarplum_sys::{
    cf,
    darwin::{Point, Rect, Size},
};

#[cfg(target_os = "macos")]
impl crate::SkyLight {
    /// The current Dock rectangle and Big Sur orientation and reason values.
    pub fn dock_bounds(&'static self) -> Option<(Rect, DockOrientation, DockReason)> {
        use sugarplum_protocol::{ClientMessage, DockBounds};

        let dock: DockBounds = self.request(ClientMessage::DockBounds)?;
        let rect = Rect {
            origin: Point {
                x: dock.rect.origin.x.into(),
                y: dock.rect.origin.y.into(),
            },
            size: Size {
                width: dock.rect.size.width.into(),
                height: dock.rect.size.height.into(),
            },
        };
        Some((rect, dock.orientation, dock.reason))
    }
}

/// The WindowServer compatibility port and the display messages logged once.
#[cfg(target_os = "macos")]
#[derive(Default)]
pub struct DisplayState {
    port: Mutex<Option<(u32, cf::Object)>>,
    port_logged: Once,
    idle_logged: Once,
}

#[cfg(target_os = "macos")]
impl DisplayState {
    /// The shared compatibility port: its name and CFMachPort, created once. A
    /// failed creation is retried by the next call.
    pub fn window_server_port(&self) -> Option<(u32, cf::Object)> {
        let mut port = crate::lock(&self.port);
        if port.is_none() {
            let name = sugarplum_sys::mach::allocate_with_send().map_or(0, |port| port.0);
            if name != 0 {
                *port = cf::mach_port(name).map(|object| (name, object));
            }
        }
        port.clone()
    }

    /// The compatibility port's name, or 0.
    pub fn server_port(&self) -> u32 {
        let name = self.window_server_port().map_or(0, |(name, _)| name);
        self.port_logged
            .call_once(|| tracing::debug!(port = name, "SLSServerPort"));
        name
    }

    /// `SLSDisplayManagerRequestDisplaysIdle` does nothing here.
    pub fn request_displays_idle(&self) {
        self.idle_logged
            .call_once(|| tracing::debug!("SLSDisplayManagerRequestDisplaysIdle ignored"));
    }
}

/// The display mode record `SLSGetDisplayModeDescriptionOfLength` returns, in
/// Big Sur's layout. `requested_length` selects the older timing fields.
pub fn mode_description(display: DisplayConfig, requested_length: usize) -> [u8; 0xd4] {
    let mut bytes = [0; 0xd4];
    let scale = display.scale_factor();
    let pixels = display.pixel_size();
    let row_bytes = pixels.width * BYTES_PER_PIXEL;
    let refresh_rate = display.refresh.0;
    let fields = [
        (0x04, 7),
        (0x08, display.size.width),
        (0x0c, display.size.height),
        (0x10, BYTES_PER_PIXEL),
        (0x14, row_bytes),
        (0x18, BYTES_PER_PIXEL * 8),
        (0x1c, 8),
        (0x20, 3),
        (0x24, refresh_rate),
        (0x28, display.size.width),
        (0x2c, display.size.height),
        (0xb4, 1),
        (0xb8, 0xd4),
        (0xbc, refresh_rate << 16),
        (0xc0, (1 << 25) | 7),
        (0xc8, pixels.width),
        (0xcc, pixels.height),
        (0xd0, (scale as f32).to_bits()),
    ];
    for (offset, value) in fields {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
    bytes[0x30..0x51].copy_from_slice(b"--------RRRRRRRRGGGGGGGGBBBBBBBB\0");

    // AppKit also requests the older layout with its timing fields at 0x74.
    if requested_length == 0x84 {
        bytes[0x74..0x78].copy_from_slice(&1u32.to_le_bytes());
        bytes[0x78..0x7c].copy_from_slice(&0x84u32.to_le_bytes());
        bytes[0x7c..0x80].copy_from_slice(&(refresh_rate << 16).to_le_bytes());
    }
    bytes
}
#[cfg(test)]
mod tests {
    use super::*;
    use sugarplum_models::{DesktopSize, DisplayScale, RefreshRate};

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn mode_description_layouts() {
        let display = DisplayConfig {
            size: DesktopSize::new(1440, 900),
            refresh: RefreshRate(75),
            scale: DisplayScale::new(1),
        };
        let current = mode_description(display, 0xd4);
        assert_eq!(current[0x08..0x10], [0xa0, 5, 0, 0, 0x84, 3, 0, 0]);
        assert_eq!(u32_at(&current, 0x14), 1440 * 4);
        assert_eq!(u32_at(&current, 0xc0), (1 << 25) | 7);
        assert_eq!(u32_at(&current, 0xc8), 1440);
        assert_eq!(u32_at(&current, 0xcc), 900);
        assert_eq!(u32_at(&current, 0xd0), 1.0f32.to_bits());
        assert_eq!(
            current[0xb4..0xc0],
            [1, 0, 0, 0, 0xd4, 0, 0, 0, 0, 0, 75, 0]
        );
        assert_eq!(current[0x74..0x84], [0; 16]);
        let legacy = mode_description(display, 0x84);
        assert_eq!(
            legacy[0x74..0x84],
            [1, 0, 0, 0, 0x84, 0, 0, 0, 0, 0, 75, 0, 0, 0, 0, 0]
        );

        let retina = DisplayConfig {
            size: DesktopSize::new(1280, 800),
            refresh: RefreshRate(60),
            scale: DisplayScale::new(2),
        };
        let desc = mode_description(retina, 0xd4);
        assert_eq!((u32_at(&desc, 0x08), u32_at(&desc, 0x0c)), (1280, 800));
        assert_eq!(u32_at(&desc, 0x14), 10240);
        assert_eq!(u32_at(&desc, 0xc0), (1 << 25) | 7);
        assert_eq!((u32_at(&desc, 0xc8), u32_at(&desc, 0xcc)), (2560, 1600));
        assert_eq!(u32_at(&desc, 0xd0), 2.0f32.to_bits());
    }
}
