use sugarplum_models::{
    DesktopPoint, DesktopSize, DesktopVector, InputSnapshot, MouseButton, MouseButtons,
};

/// Presses closer together than this, and near each other, count as one sequence.
const CLICK_INTERVAL_NS: u64 = 500_000_000;
/// How far the pointer may move between the presses of a sequence.
const CLICK_DISTANCE: u32 = 4;

#[derive(Clone, Copy, Debug)]
struct Click {
    button: MouseButton,
    timestamp_ns: u64,
    position: DesktopPoint,
    count: u32,
}

/// The pointer's position and buttons.
#[derive(Default)]
pub(crate) struct Pointer {
    pub position: DesktopPoint,
    /// The position including movement smaller than a point.
    exact: (f64, f64),
    buttons: MouseButtons,
    event_number: u32,
    numbers: [u32; MouseButton::COUNT],
    counts: [u32; MouseButton::COUNT],
    last_click: Option<Click>,
    pub timestamp_ns: u64,
}

impl Pointer {
    /// Jump to a position.
    pub fn place(&mut self, position: DesktopPoint) {
        self.position = position;
        self.exact = (f64::from(position.x), f64::from(position.y));
    }

    /// Where a relative movement leads, clamped to the desktop. Movement smaller
    /// than a point accumulates.
    pub fn moved_by(&mut self, delta: DesktopVector, desktop: DesktopSize) -> DesktopPoint {
        let limit = |extent: u32| f64::from(extent.saturating_sub(1));
        self.exact = (
            (self.exact.0 + delta.x).clamp(0.0, limit(desktop.width)),
            (self.exact.1 + delta.y).clamp(0.0, limit(desktop.height)),
        );
        DesktopPoint::new(self.exact.0 as i32, self.exact.1 as i32)
    }

    pub fn snapshot(&self, button: Option<MouseButton>) -> InputSnapshot {
        let (event_number, click_count) = button
            .map(|button| (self.numbers[button.index()], self.counts[button.index()]))
            .unwrap_or_default();
        InputSnapshot {
            timestamp_ns: self.timestamp_ns,
            buttons: self.buttons,
            event_number,
            click_count,
        }
    }

    pub fn button(&mut self, button: MouseButton, pressed: bool, timestamp_ns: u64) {
        self.timestamp_ns = timestamp_ns;
        if pressed {
            self.buttons.insert(button.mask());
            let count = self
                .last_click
                .filter(|last| {
                    last.button == button
                        && timestamp_ns.saturating_sub(last.timestamp_ns) <= CLICK_INTERVAL_NS
                        && last.position.x.abs_diff(self.position.x) < CLICK_DISTANCE
                        && last.position.y.abs_diff(self.position.y) < CLICK_DISTANCE
                })
                .map_or(1, |last| last.count.saturating_add(1));
            self.event_number = self.event_number.wrapping_add(1);
            self.numbers[button.index()] = self.event_number;
            self.counts[button.index()] = count;
            self.last_click = Some(Click {
                button,
                timestamp_ns,
                position: self.position,
                count,
            });
        } else {
            self.buttons.remove(button.mask());
        }
    }

    /// Forget buttons and click sequences.
    pub fn reset(&mut self) {
        self.buttons = MouseButtons::empty();
        self.last_click = None;
        self.numbers.fill(0);
        self.counts.fill(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: MouseButton = MouseButton::Left;

    #[test]
    fn click_sequences_use_position_and_time_even_without_a_recipient() {
        let mut pointer = Pointer::default();
        pointer.place(DesktopPoint::new(10, 20));
        let ms = 1_000_000;
        pointer.button(LEFT, true, 1000 * ms);
        pointer.button(LEFT, false, 1050 * ms);
        assert_eq!(
            pointer.snapshot(Some(LEFT)),
            InputSnapshot {
                timestamp_ns: 1050 * ms,
                buttons: MouseButtons::empty(),
                event_number: 1,
                click_count: 1,
            }
        );
        pointer.position.x = 13;
        pointer.button(LEFT, true, 1400 * ms);
        let second = pointer.snapshot(Some(LEFT));
        assert_eq!((second.event_number, second.click_count), (2, 2));
        pointer.button(LEFT, false, 1450 * ms);
        pointer.position.x = 17;
        pointer.button(LEFT, true, 1500 * ms);
        assert_eq!(pointer.snapshot(Some(LEFT)).click_count, 1);
        pointer.button(LEFT, false, 1550 * ms);
        pointer.button(LEFT, true, 2100 * ms);
        assert_eq!(pointer.snapshot(Some(LEFT)).click_count, 1);
    }

    #[test]
    fn relative_motion_accumulates_and_clamps() {
        let desktop = DesktopSize::new(1280, 800);
        let mut pointer = Pointer::default();
        let mut step = |from: (i32, i32), x: f64, y: f64| {
            pointer.place(from.into());
            pointer.moved_by(DesktopVector::new(x, y), desktop)
        };
        assert_eq!(step((10, 10), 2.0, -3.0), DesktopPoint::new(12, 7));
        assert_eq!(step((1, 1), -25.0, -25.0), DesktopPoint::new(0, 0));
        assert_eq!(
            step((1270, 790), 250.0, 250.0),
            DesktopPoint::new(1279, 799)
        );
        // Movement smaller than a point is kept, not lost.
        let half = DesktopVector::new(0.5, 0.0);
        pointer.place(DesktopPoint::zero());
        assert_eq!(pointer.moved_by(half, desktop).x, 0);
        assert_eq!(pointer.moved_by(half, desktop).x, 1);
    }
}
