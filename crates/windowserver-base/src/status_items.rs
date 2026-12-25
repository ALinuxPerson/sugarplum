//! Which windows are status items, and in what order they are in the menu bar.

use sugarplum_models::{StatusItemFlags, StatusItemPriority, StatusItemRegistration};

use crate::WindowKey;

/// A status item in the menu bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StatusItem {
    /// Its window.
    pub key: WindowKey,
    /// How its app asked for it to be placed.
    pub registration: StatusItemRegistration,
    /// Whether the last layout had room for it: not until there was one.
    pub shown: bool,
}

/// What [`StatusItems::register`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Registered {
    /// The window is a status item now.
    New,
    /// The window was one, and has the new values.
    Updated,
    /// The window is one of another priority, which stays as it was.
    Refused,
}

/// The status items, from the right end of the bar to the left. The order does not depend on stacking or on window numbers.
#[derive(Debug, Default)]
pub(crate) struct StatusItems(Vec<StatusItem>);

impl StatusItems {
    /// Make a window a status item, or change how it is one. An item keeps its priority and its index, and the preferred
    /// position it had if the new registration has none, as on Big Sur.
    pub fn register(&mut self, key: WindowKey, registration: StatusItemRegistration) -> Registered {
        let done = if let Some(item) = self.0.iter_mut().find(|item| item.key == key) {
            let kept = item.registration;
            if kept.priority != registration.priority {
                return Registered::Refused;
            }
            item.registration = StatusItemRegistration {
                index: kept.index,
                preferred_position: registration.preferred_position.or(kept.preferred_position),
                ..registration
            };
            Registered::Updated
        } else {
            let item = StatusItem {
                key,
                registration,
                shown: false,
            };
            self.0.insert(self.place_of(&registration), item);
            Registered::New
        };
        self.sort();
        done
    }

    /// Where a new item goes in before the items are sorted: after those of a higher priority, and then after as many of
    /// those with an index as its own index says.
    fn place_of(&self, new: &StatusItemRegistration) -> usize {
        let Some(index) = new.index else {
            return self.0.len();
        };
        let mut passed = 0;
        self.0
            .iter()
            .position(|item| {
                let registration = &item.registration;
                if registration.priority > new.priority {
                    return false;
                }
                let here = passed == index || registration.index.is_none();
                passed += 1;
                here
            })
            .unwrap_or(self.0.len())
    }

    /// Sort the items by priority, and those of the same priority by how near the right end they want to be. Items that
    /// compare the same stay in the order they are in.
    fn sort(&mut self) {
        const fn priority(item: &StatusItemRegistration) -> StatusItemPriority {
            let by_position = item.preferred_position.is_some()
                && item
                    .flags
                    .contains(StatusItemFlags::POSITION_BEFORE_PRIORITY);
            if by_position {
                StatusItemPriority::ORDINARY
            } else {
                item.priority
            }
        }
        let position = |item: &StatusItemRegistration| {
            item.preferred_position
                .map_or(f32::INFINITY, |position| position.get())
        };
        self.0.sort_by(|a, b| {
            let (a, b) = (&a.registration, &b.registration);
            priority(b)
                .cmp(&priority(a))
                .then_with(|| position(a).total_cmp(&position(b)))
        });
    }

    /// The status item a window is, if it is one.
    pub fn get(&self, key: WindowKey) -> Option<&StatusItem> {
        self.0.iter().find(|item| item.key == key)
    }

    /// Whether a window is a status item.
    pub fn contains(&self, key: WindowKey) -> bool {
        self.get(key).is_some()
    }

    /// The items from right to left.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut StatusItem> {
        self.0.iter_mut()
    }

    /// The window is a status item no more. Returns whether it was one.
    pub fn remove(&mut self, key: WindowKey) -> bool {
        let before = self.0.len();
        self.0.retain(|item| item.key != key);
        self.0.len() != before
    }

    /// Forget the items whose window `keep` does not keep.
    pub fn retain(&mut self, keep: impl Fn(WindowKey) -> bool) {
        self.0.retain(|item| keep(item.key));
    }
}

#[cfg(test)]
mod tests {
    use euclid::Length;
    use sugarplum_models::{Pid, WindowId};

    use super::*;

    const ORDINARY: i32 = StatusItemPriority::ORDINARY.0;

    fn asks(priority: i32, index: Option<u32>, position: Option<f32>) -> StatusItemRegistration {
        StatusItemRegistration {
            priority: StatusItemPriority(priority),
            index,
            preferred_position: position.map(Length::new),
            ..StatusItemRegistration::default()
        }
    }

    const fn key(wid: u32) -> WindowKey {
        (Pid(1), WindowId(wid))
    }

    /// The bar after these items were registered in turn, from right to left.
    fn bar(items: &[(u32, StatusItemRegistration)]) -> Vec<u32> {
        let mut bar = StatusItems::default();
        for &(wid, registration) in items {
            assert_eq!(bar.register(key(wid), registration), Registered::New);
        }
        order(&bar)
    }

    fn order(bar: &StatusItems) -> Vec<u32> {
        bar.0.iter().map(|item| item.key.1.0).collect()
    }

    #[test]
    fn the_recorded_bar_has_its_order_whichever_app_is_first() {
        // `goal27-mig-status-items`.
        let flags = |mut item: StatusItemRegistration, flags| {
            item.flags = StatusItemFlags::from_bits_retain(flags);
            item
        };
        let eject = (66, flags(asks(ORDINARY, Some(5), None), 0x51));
        let time_machine = (69, flags(asks(ORDINARY, Some(20), None), 0x51));
        let clock = (72, flags(asks(i32::MAX - 10, Some(0), None), 0x11));
        let control_center = (74, flags(asks(i32::MAX - 30, Some(1), None), 0x11));
        let wifi = (76, flags(asks(ORDINARY, Some(3), Some(283.0)), 0x51));
        for items in [
            [eject, time_machine, clock, control_center, wifi],
            [clock, control_center, wifi, eject, time_machine],
            [clock, eject, control_center, time_machine, wifi],
        ] {
            assert_eq!(bar(&items), [72, 74, 76, 66, 69]);
        }
    }

    #[test]
    fn items_that_say_nothing_about_their_place_are_in_registration_order() {
        let plain = StatusItemRegistration::default();
        assert_eq!(bar(&[(3, plain), (1, plain), (2, plain)]), [3, 1, 2]);
    }

    #[test]
    fn an_index_counts_the_items_that_have_one() {
        let indexed = |index| asks(ORDINARY, Some(index), None);
        let first = [(1, indexed(0)), (2, indexed(1)), (3, indexed(2))];
        assert_eq!(bar(&first), [1, 2, 3]);
        for (index, want) in [
            (0, [4, 1, 2, 3]),
            (1, [1, 4, 2, 3]),
            (2, [1, 2, 4, 3]),
            (9, [1, 2, 3, 4]),
        ] {
            assert_eq!(bar(&[&first[..], &[(4, indexed(index))]].concat()), want);
        }
        // Items of a higher priority do not count, and an item without an index ends the count.
        let high = (5, asks(ORDINARY + 1, Some(0), None));
        let plain = (6, asks(ORDINARY, None, None));
        assert_eq!(bar(&[high, first[0], (4, indexed(1))]), [5, 1, 4]);
        assert_eq!(bar(&[first[0], plain, (4, indexed(9))]), [1, 4, 6]);
        assert_eq!(bar(&[plain, (4, indexed(9))]), [4, 6]);
    }

    #[test]
    fn a_nearer_position_is_further_right_and_none_is_furthest_left() {
        let at = |position| asks(ORDINARY, None, Some(position));
        let items = [
            (1, asks(ORDINARY, None, None)),
            (2, at(300.0)),
            (3, at(100.0)),
            (4, asks(ORDINARY - 1, None, Some(1.0))),
        ];
        assert_eq!(bar(&items), [3, 2, 1, 4]);
    }

    #[test]
    fn a_position_can_count_before_the_priority() {
        let low = |flags, position| {
            let mut item = asks(1, None, position);
            item.flags = flags;
            item
        };
        let flag = StatusItemFlags::POSITION_BEFORE_PRIORITY;
        let items = [
            (1, asks(ORDINARY, None, Some(200.0))),
            (2, low(flag, Some(100.0))),
            (3, low(StatusItemFlags::empty(), Some(50.0))),
            (4, low(flag, None)),
        ];
        assert_eq!(bar(&items), [2, 1, 3, 4]);
    }

    #[test]
    fn an_item_is_changed_but_keeps_its_priority_index_and_position() {
        let mut bar = StatusItems::default();
        bar.register(key(1), asks(ORDINARY, Some(0), Some(100.0)));
        bar.register(key(2), asks(ORDINARY, Some(1), Some(200.0)));
        let changed = asks(ORDINARY + 1, None, Some(300.0));
        assert_eq!(bar.register(key(1), changed), Registered::Refused);
        assert_eq!(order(&bar), [1, 2]);
        let moved = asks(ORDINARY, None, Some(300.0));
        assert_eq!(bar.register(key(1), moved), Registered::Updated);
        assert_eq!(order(&bar), [2, 1]);
        let mut quiet = asks(ORDINARY, None, None);
        quiet.flags = StatusItemFlags::UNREPORTED;
        assert_eq!(bar.register(key(1), quiet), Registered::Updated);
        let kept = StatusItemRegistration {
            index: Some(0),
            preferred_position: moved.preferred_position,
            ..quiet
        };
        assert_eq!(bar.get(key(1)).map(|item| item.registration), Some(kept));
    }
}
