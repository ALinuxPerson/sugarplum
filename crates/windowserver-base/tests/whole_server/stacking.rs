//! The order of windows: levels, ordering groups and transactions.

use sugarplum_models::{DesktopPoint, GroupOrdering, OrderPlace, Seq, WindowId, WindowLevel};
use sugarplum_protocol::transaction::{self, Operation};
use sugarplum_protocol::{ClientMessage, Header, Metadata, ServerMessage};
use sugarplum_windowserver_base::{Effects, Window, WindowKey};

use crate::support::{
    Client, Server, TRACKING_MASK, activations, add_window, add_window_quietly, at, connect,
    events_to, exchange, menu_bars, move_pointer, open, rect, send, server, set_background_mask,
    status_item,
};

#[test]
fn visible_windows_use_four_tiers() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let (popup, menu, normal) = (
        WindowLevel::PopUpMenu,
        WindowLevel::MainMenu,
        WindowLevel::Normal,
    );
    let square = rect(0, 0, 100, 100);
    let popup = add_window(&mut server, a, "Popup", popup, square);
    let image = add_window(&mut server, a, "Bar image", menu, rect(0, 0, 1280, 24));
    let _ = send(&mut server, a, menu_bars(image, None));
    let screen = rect(0, 0, 1280, 800);
    let dock = add_window(&mut server, b, "Dock", WindowLevel::Dock, screen);
    let inner = rect(100, 100, 200, 200);
    let normal = add_window(&mut server, a, "Normal", normal, inner);
    assert_eq!(server.active_pid(), Some(a.pid));

    let ordered: Vec<WindowKey> = server.visible_windows().map(Window::key).collect();
    // The bar's image window is not a window on screen: the server draws the bar between the Dock
    // and the pop-up.
    assert_eq!(ordered, vec![normal, dock, popup]);
    // A pop-up menu is on top but never where the keyboard goes.
    assert_eq!(server.front_window(), Some(normal));
}

#[test]
fn a_level_message_moves_a_window_to_the_top_tier_and_makes_it_the_open_menu() {
    let mut server = server();
    let (tracker, _) = connect(&mut server, 10);
    let (other, _) = connect(&mut server, 20);
    let _ = add_window(
        &mut server,
        other,
        "Other",
        WindowLevel::Normal,
        rect(200, 100, 300, 300),
    );
    let banner = add_window(
        &mut server,
        tracker,
        "Banner",
        WindowLevel::MainMenu,
        rect(0, 0, 1280, 24),
    );
    let menu = add_window(
        &mut server,
        tracker,
        "Menu",
        WindowLevel::Normal,
        rect(600, 300, 100, 100),
    );
    let _ = move_pointer(&mut server, 900, 700, at(1));
    let _ = set_background_mask(&mut server, tracker, TRACKING_MASK);
    let order =
        |server: &Server| -> Vec<WindowKey> { server.visible_windows().map(Window::key).collect() };
    // At level 0 the menu is an ordinary window under the menu bar, and moves are not for it.
    assert_eq!(order(&server).last(), Some(&banner));
    let moved = move_pointer(&mut server, 250, 150, at(2));
    assert!(
        events_to(&moved, tracker.id)
            .iter()
            .all(|event| event.wid != menu.1)
    );

    let level = ClientMessage::Level {
        wid: menu.1,
        level: WindowLevel::PopUpMenu,
    };
    let _ = send(&mut server, tracker, level);
    assert_eq!(order(&server).last(), Some(&menu));
    let moved = move_pointer(&mut server, 260, 160, at(3));
    let [event] = events_to(&moved, tracker.id)[..] else {
        panic!("one move for the tracking app");
    };
    assert_eq!((event.wid, event.owner), (menu.1, tracker.id));
}

/// Send a transaction: one `Transaction` message with its operations as the payload.
fn transaction(server: &mut Server, client: Client, operations: &[Operation]) -> Effects {
    let payload = transaction::encode(operations);
    let header = Header {
        pid: client.pid,
        seq: Seq::default(),
    };
    let message = ClientMessage::Transaction {
        len: payload.len() as u32,
    };
    server.handle(client.id, header, message, &payload)
}

const fn txn_order(window: WindowKey, place: OrderPlace) -> Operation {
    Operation::Order {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    }
}

const fn txn_group(window: WindowKey, place: OrderPlace) -> Operation {
    Operation::OrderGroup {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    }
}

fn attach(server: &mut Server, client: Client, parent: WindowKey, child: WindowKey) {
    let message = ClientMessage::AddToOrderingGroup {
        parent: parent.1,
        child: child.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(server, client, message);
}

fn stack(server: &Server) -> Vec<WindowKey> {
    server.visible_windows().map(Window::key).collect()
}

fn level_of(server: &mut Server, client: Client, window: WindowKey) -> (WindowLevel, bool) {
    let metadata: Metadata = exchange(
        server,
        client,
        ClientMessage::WindowMetadata { wid: window.1 },
    )
    .body()
    .expect("metadata");
    (metadata.level, metadata.ordered)
}

/// A document, its save sheet and the sheet's second window (all of A, attached as AppKit does), and a
/// window of B on top of them.
fn sheet_setup() -> (Server, Client, Client, [WindowKey; 3], WindowKey) {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let document = add_window_quietly(&mut server, a, "Doc", normal, rect(0, 0, 300, 300));
    let sheet = add_window_quietly(&mut server, a, "Sheet", normal, rect(20, 0, 200, 100));
    let extra = add_window_quietly(&mut server, a, "Sheet 2", normal, rect(30, 0, 100, 50));
    let other = add_window_quietly(&mut server, b, "B", normal, rect(400, 0, 100, 100));
    attach(&mut server, a, document, sheet);
    attach(&mut server, a, sheet, extra);
    assert_eq!(stack(&server), [document, sheet, extra, other]);
    (server, a, b, [document, sheet, extra], other)
}

#[test]
fn a_transaction_applies_its_operations_in_one_call_and_skips_windows_it_does_not_own() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    // A second connection of the same process: its windows are not A's.
    let a2 = open(&mut server, 10);
    let _ = exchange(&mut server, a2, ClientMessage::Connect);
    let normal = WindowLevel::Normal;
    let mine = add_window_quietly(&mut server, a, "Mine", normal, rect(0, 0, 100, 100));
    let theirs = add_window_quietly(&mut server, a2, "Theirs", normal, rect(200, 0, 100, 100));
    let level = WindowLevel::PopUpMenu;
    let _ = transaction(&mut server, a, &[txn_order(mine, OrderPlace::Above)]);
    assert_eq!(level_of(&mut server, a, mine), (WindowLevel::Normal, true));
    let fx = transaction(
        &mut server,
        a,
        &[
            Operation::SetLevel { wid: mine.1, level },
            Operation::SetLevel {
                wid: theirs.1,
                level,
            },
            txn_order(theirs, OrderPlace::Out),
            txn_order(mine, OrderPlace::Out),
        ],
    );
    assert!(fx.redraw);
    // Both of mine landed together; the other connection's window is untouched.
    assert_eq!(level_of(&mut server, a, mine), (level, false));
    assert_eq!(level_of(&mut server, a2, theirs).0, WindowLevel::Normal);
    assert_eq!(stack(&server), [theirs]);
    // Nothing is applied when the operations are only added: an empty payload changes nothing.
    assert!(!transaction(&mut server, a, &[]).redraw);
}

#[test]
fn a_group_order_moves_the_document_with_its_sheets_in_order() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Above)]);
    assert_eq!(stack(&server), [other, document, sheet, extra]);
    // A single order moves only that window.
    let _ = transaction(&mut server, b, &[txn_order(other, OrderPlace::Above)]);
    assert_eq!(stack(&server), [document, sheet, extra, other]);
    let _ = transaction(&mut server, a, &[txn_order(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    // The group order brings the sheet and its window back directly above the document.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [other, document, sheet, extra]);
}

#[test]
fn a_group_order_out_orders_the_attached_windows_out_and_back_in_keeps_the_others_out() {
    let (mut server, a, _, [document, sheet, extra], other) = sheet_setup();
    let fx = transaction(&mut server, a, &[txn_group(document, OrderPlace::Out)]);
    assert!(fx.redraw);
    assert_eq!(stack(&server), [other]);
    for window in [document, sheet, extra] {
        assert!(!level_of(&mut server, a, window).1);
    }
    // Ordering the document in again does not bring back windows that are out.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [other, document]);
    // Bring the sheets back one at a time, then a group order places them against the document.
    let _ = transaction(
        &mut server,
        a,
        &[
            txn_order(extra, OrderPlace::Front),
            txn_order(sheet, OrderPlace::Front),
            txn_group(document, OrderPlace::Front),
        ],
    );
    assert_eq!(stack(&server), [other, document, sheet, extra]);
}

fn copy_group(server: &mut Server, client: Client, window: WindowKey) -> Vec<WindowId> {
    let header = Header {
        pid: client.pid,
        seq: Seq(44),
    };
    let message = ClientMessage::CopyOrderingGroup { wid: window.1 };
    let fx = server.handle(client.id, header, message, &[]);
    let delivery = fx
        .deliveries
        .into_iter()
        .find(|delivery| matches!(delivery.message, ServerMessage::OrderingGroup { .. }))
        .expect("an ordering group reply");
    let ServerMessage::OrderingGroup { seq, len } = delivery.message else {
        unreachable!();
    };
    assert_eq!((seq, len as usize), (Seq(44), delivery.payload.len()));
    delivery
        .payload
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&word| WindowId(u32::from_le_bytes(word)))
        .collect()
}

#[test]
fn copying_a_group_lists_the_attached_windows_in_group_order_for_the_owner_only() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    assert_eq!(copy_group(&mut server, a, sheet), [extra.1]);
    assert_eq!(copy_group(&mut server, a, extra), []);
    // Another connection's window, or one that is not the sender's, has no group to copy.
    assert_eq!(copy_group(&mut server, b, other), []);
    assert_eq!(copy_group(&mut server, b, document), []);
    // Attaching the document under its own descendant is refused.
    let message = ClientMessage::AddToOrderingGroup {
        parent: extra.1,
        child: document.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(&mut server, a, message);
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    // Attaching to a window of another connection is refused too.
    let foreign = ClientMessage::AddToOrderingGroup {
        parent: other.1,
        child: document.1,
        ordering: GroupOrdering::Above,
    };
    let _ = send(&mut server, a, foreign);
    assert_eq!(copy_group(&mut server, a, document), [sheet.1, extra.1]);
    // Removing a window takes it out of its parent's group, and its own windows stay with it.
    let _ = send(
        &mut server,
        a,
        ClientMessage::RemoveFromOrderingGroup { wid: sheet.1 },
    );
    assert_eq!(copy_group(&mut server, a, document), []);
    assert_eq!(copy_group(&mut server, a, sheet), [extra.1]);
}

#[test]
fn a_whole_group_is_listed_top_to_bottom_from_any_of_its_windows() {
    let (mut server, a, _, [document, sheet, extra], other) = sheet_setup();
    for window in [document, sheet, extra] {
        assert_eq!(
            server.ordering_group(window),
            [extra.1, sheet.1, document.1]
        );
    }
    assert_eq!(server.ordering_group(other), []);
    let remove = ClientMessage::RemoveFromOrderingGroup { wid: sheet.1 };
    let _ = send(&mut server, a, remove);
    assert_eq!(server.ordering_group(document), []);
    assert_eq!(server.ordering_group(extra), [extra.1, sheet.1]);
}

#[test]
fn a_reset_detaches_the_window_from_its_group() {
    let (mut server, a, _, [document, sheet, extra], other) = sheet_setup();
    let _ = transaction(&mut server, a, &[Operation::Reset { wid: document.1 }]);
    assert_eq!(copy_group(&mut server, a, document), []);
    // The document goes to the top alone; the sheet and its window stay where they were.
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
}

#[test]
fn releasing_a_window_or_disconnecting_drops_its_group_links() {
    let (mut server, a, _, [document, sheet, extra], _) = sheet_setup();
    let _ = send(&mut server, a, ClientMessage::Release { wid: sheet.1 });
    assert_eq!(copy_group(&mut server, a, document), []);
    assert_eq!(copy_group(&mut server, a, extra), []);
    let _ = transaction(&mut server, a, &[txn_group(document, OrderPlace::Front)]);
    assert_eq!(stack(&server).last(), Some(&document));

    let (mut server, a, b, [document, ..], other) = sheet_setup();
    let _ = server.disconnect(a.id);
    assert_eq!(stack(&server), [other]);
    let (again, _) = connect(&mut server, a.pid.0);
    assert_eq!(copy_group(&mut server, again, document), []);
    assert_eq!(copy_group(&mut server, b, other), []);
}

#[test]
fn orders_without_a_relative_window_stay_in_their_level() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let desktop = add_window_quietly(
        &mut server,
        a,
        "Desktop",
        WindowLevel::DesktopIcon,
        rect(0, 0, 1280, 800),
    );
    let one = add_window_quietly(
        &mut server,
        a,
        "1",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let two = add_window_quietly(
        &mut server,
        a,
        "2",
        WindowLevel::Normal,
        rect(0, 0, 100, 100),
    );
    let floating = add_window_quietly(
        &mut server,
        a,
        "F",
        WindowLevel::Floating,
        rect(0, 0, 50, 50),
    );
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    let order_of = |window: WindowKey, place| Operation::Order {
        wid: window.1,
        place,
        relative: WindowId::NONE,
    };
    // Raising goes to the top of the level: above the other normal windows, not above the floating one
    // that is already higher in the order.
    let _ = transaction(&mut server, a, &[order_of(one, OrderPlace::Above)]);
    assert_eq!(stack(&server), [desktop, two, one, floating]);
    // Lowering goes to the bottom of the level, above the desktop window below it.
    let _ = transaction(&mut server, a, &[order_of(one, OrderPlace::Below)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // The desktop window raised stays below the normal ones.
    let _ = transaction(&mut server, a, &[order_of(desktop, OrderPlace::Front)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // Mode 2 ignores the relative window; mode 1 puts the window directly above it; -1 directly below.
    let with = |window: WindowKey, place, relative: WindowKey| Operation::Order {
        wid: window.1,
        place,
        relative: relative.1,
    };
    let _ = transaction(&mut server, a, &[with(one, OrderPlace::Front, desktop)]);
    assert_eq!(stack(&server), [desktop, two, one, floating]);
    let _ = transaction(&mut server, a, &[with(one, OrderPlace::Above, desktop)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
    // Against a window of another level it stays in its own.
    let _ = transaction(&mut server, a, &[with(floating, OrderPlace::Below, two)]);
    assert_eq!(stack(&server), [desktop, one, two, floating]);
}

const fn level(window: WindowKey, level: WindowLevel) -> ClientMessage {
    ClientMessage::Level {
        wid: window.1,
        level,
    }
}

#[test]
fn a_desktop_window_that_gets_its_level_after_its_first_frame_goes_behind_other_apps_windows() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let (b, _) = connect(&mut server, 20);
    let normal = WindowLevel::Normal;
    let calculator = add_window(
        &mut server,
        a,
        "Calculator",
        normal,
        rect(100, 100, 232, 321),
    );
    let desktop = add_window_quietly(&mut server, b, "Desktop", normal, rect(0, 0, 1280, 800));
    let point = DesktopPoint::new(150, 150);
    assert_eq!(stack(&server), [calculator, desktop]);
    assert_eq!(server.window_at(point), Some(desktop));

    let fx = send(&mut server, b, level(desktop, WindowLevel::DesktopIcon));
    assert!(fx.redraw);
    assert_eq!(stack(&server), [desktop, calculator]);
    assert_eq!(server.window_at(point), Some(calculator));
    assert_eq!(server.active_pid(), Some(a.pid));
    assert!(activations(&fx).is_empty());
}

#[test]
fn a_level_change_puts_a_window_on_top_of_its_new_level() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    let add = |server: &mut Server, client, level| {
        add_window_quietly(server, client, "W", level, rect(0, 0, 100, 100))
    };
    // By the direct message and in a transaction alike.
    for in_transaction in [false, true] {
        let mut server = server();
        let (a, _) = connect(&mut server, 10);
        let [low, one, two, three, high] =
            [BackstopMenu, Normal, Normal, Normal, Floating].map(|at| add(&mut server, a, at));
        let set = |server: &mut Server, window: WindowKey, to: WindowLevel| {
            let _ = if in_transaction {
                let wid = window.1;
                transaction(server, a, &[Operation::SetLevel { wid, level: to }])
            } else {
                send(server, a, level(window, to))
            };
            stack(server)
        };
        assert_eq!(
            set(&mut server, one, Floating),
            [low, two, three, high, one]
        );
        assert_eq!(
            set(&mut server, three, BackstopMenu),
            [low, three, two, high, one]
        );
        // Back into a level that has a window, from above and from below.
        assert_eq!(set(&mut server, one, Normal), [low, three, two, one, high]);
        assert_eq!(
            set(&mut server, three, Normal),
            [low, two, one, three, high]
        );
        // The level it already has moves nothing.
        assert_eq!(set(&mut server, two, Normal), [low, two, one, three, high]);
    }
}

#[test]
fn an_order_against_a_window_of_another_level_stays_in_the_windows_own() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    for place in [OrderPlace::Above, OrderPlace::Below] {
        let mut server = server();
        let (a, _) = connect(&mut server, 10);
        let [low, one, two, three, high] = [BackstopMenu, Normal, Normal, Normal, Floating]
            .map(|at| add_window_quietly(&mut server, a, "W", at, rect(0, 0, 100, 100)));
        let mut order = |window: WindowKey, relative: WindowKey| {
            let order = Operation::Order {
                wid: window.1,
                place,
                relative: relative.1,
            };
            let _ = transaction(&mut server, a, &[order]);
            stack(&server)
        };
        assert_eq!(order(two, high), [low, one, three, two, high], "{place:?}");
        assert_eq!(order(three, low), [low, three, one, two, high], "{place:?}");
    }
}

/// One app's windows Q (below the normal level), A to E (normal) and X to Z (floating), all on screen, in
/// ordering groups. Big Sur was recorded with the same windows, so its stacks can be compared as they are.
struct Grouped {
    server: Server,
    client: Client,
    keys: Vec<(char, WindowKey)>,
}

impl Grouped {
    /// `links` are the parent, the child and where the child is attached, in order.
    fn new(links: &[(char, char, GroupOrdering)]) -> Self {
        let mut server = server();
        let (client, _) = connect(&mut server, 10);
        let keys = "QABCDEXYZ"
            .chars()
            .map(|name| {
                let level = match name {
                    'Q' => WindowLevel::Other(-1),
                    'X'..='Z' => WindowLevel::Floating,
                    _ => WindowLevel::Normal,
                };
                let square = rect(0, 0, 100, 100);
                (
                    name,
                    add_window_quietly(&mut server, client, "W", level, square),
                )
            })
            .collect();
        let mut grouped = Self {
            server,
            client,
            keys,
        };
        for &(parent, child, ordering) in links {
            let message = ClientMessage::AddToOrderingGroup {
                parent: grouped.key(parent).1,
                child: grouped.key(child).1,
                ordering,
            };
            let _ = send(&mut grouped.server, client, message);
        }
        assert_eq!(grouped.stack(), "ZYXEDCBAQ");
        grouped
    }

    fn key(&self, name: char) -> WindowKey {
        self.keys.iter().find(|&&(n, _)| n == name).unwrap().1
    }

    /// The windows on screen, front to back, as the recordings write them.
    fn stack(&self) -> String {
        let name = |window| self.keys.iter().find(|&&(_, key)| key == window).unwrap().0;
        stack(&self.server).into_iter().rev().map(name).collect()
    }

    fn set_level(&mut self, window: char, to: WindowLevel) -> String {
        let message = level(self.key(window), to);
        let _ = send(&mut self.server, self.client, message);
        self.stack()
    }

    fn order(&mut self, window: char, place: OrderPlace) {
        let order = txn_order(self.key(window), place);
        let _ = transaction(&mut self.server, self.client, &[order]);
    }

    fn order_group(&mut self, window: char, place: OrderPlace, relative: char) -> String {
        let order = Operation::OrderGroup {
            wid: self.key(window).1,
            place,
            relative: self.key(relative).1,
        };
        let _ = transaction(&mut self.server, self.client, &[order]);
        self.stack()
    }
}

/// The stacks are Big Sur's.
#[test]
fn a_level_change_takes_the_group_at_the_new_level_along_if_a_window_belongs_above() {
    use GroupOrdering::{Above, Below};
    use WindowLevel::{Floating, Normal};
    for (links, window, to, expected) in [
        // The topmost of the group at the new level moves alone.
        (&[('A', 'X', Above)][..], 'X', Normal, "ZYXEDCBAQ"),
        (
            &[('A', 'B', Above), ('A', 'X', Above)],
            'X',
            Normal,
            "ZYXEDCBAQ",
        ),
        (
            &[('A', 'C', Above), ('C', 'X', Above)],
            'X',
            Normal,
            "ZYXEDCBAQ",
        ),
        // Otherwise all of them move, those below the window too.
        (
            &[('A', 'X', Below), ('A', 'C', Above)],
            'X',
            Normal,
            "ZYCAXEDBQ",
        ),
        (
            &[('A', 'C', Above), ('C', 'X', Below)],
            'X',
            Normal,
            "ZYCAXEDBQ",
        ),
        (
            &[('A', 'X', Above), ('A', 'C', Above)],
            'X',
            Normal,
            "ZYCXAEDBQ",
        ),
        (
            &[('A', 'X', Above), ('X', 'B', Above)],
            'X',
            Normal,
            "ZYBXAEDCQ",
        ),
        // A parent that goes to the level of its children.
        (&[('A', 'X', Above)], 'A', Floating, "XAZYEDCBQ"),
        (
            &[('A', 'Z', Above), ('A', 'X', Above)],
            'A',
            Floating,
            "XZAYEDCBQ",
        ),
        (
            &[('A', 'X', Above), ('A', 'Y', Below)],
            'A',
            Floating,
            "XAYZEDCBQ",
        ),
        // The level it has moves nothing, although its group is not together.
        (&[('A', 'C', Above)], 'A', Normal, "ZYXEDCBAQ"),
    ] {
        let mut grouped = Grouped::new(links);
        assert_eq!(
            grouped.set_level(window, to),
            expected,
            "{links:?} {window} to {to}"
        );
    }
}

#[test]
fn a_group_that_a_level_change_split_comes_together_at_the_level_they_share_again() {
    use WindowLevel::{Floating, Normal};
    let mut grouped = Grouped::new(&[('A', 'C', GroupOrdering::Above)]);
    // The child stays at its level, and is there when the parent comes back.
    assert_eq!(grouped.set_level('A', Floating), "AZYXEDCBQ");
    assert_eq!(grouped.set_level('A', Normal), "ZYXCAEDBQ");
}

#[test]
fn windows_that_are_ordered_out_are_not_moved_with_a_group_and_move_none_of_it() {
    use WindowLevel::Floating;
    // The child is out: the parent goes to the top alone.
    let mut grouped = Grouped::new(&[('A', 'X', GroupOrdering::Above)]);
    grouped.order('X', OrderPlace::Out);
    assert_eq!(grouped.set_level('A', Floating), "AZYEDCBQ");
    // The parent is out: it stays out, and its child stays where it is.
    let mut grouped = Grouped::new(&[('A', 'X', GroupOrdering::Above)]);
    grouped.order('A', OrderPlace::Out);
    assert_eq!(grouped.set_level('A', Floating), "ZYXEDCBQ");
}

/// The stacks in the list are Big Sur's.
#[test]
fn a_group_order_against_a_window_keeps_siblings_of_other_levels_out_of_each_others_way() {
    use GroupOrdering::{Above, Below};
    use OrderPlace::{Above as Over, Below as Under};
    for (links, window, place, relative, expected) in [
        (
            &[('B', 'X', Above), ('B', 'D', Above)][..],
            'B',
            Over,
            'A',
            "ZYXECDBAQ",
        ),
        (
            &[('B', 'D', Above), ('B', 'X', Above)],
            'B',
            Over,
            'A',
            "ZYXECDBAQ",
        ),
        (
            &[('B', 'X', Above), ('B', 'E', Above), ('B', 'D', Above)],
            'B',
            Over,
            'A',
            "ZYXCDEBAQ",
        ),
        (
            &[('D', 'Q', Below), ('D', 'A', Below)],
            'D',
            Under,
            'C',
            "ZYXECDABQ",
        ),
        (&[('B', 'X', Above)], 'B', Over, 'D', "ZYXEBDCAQ"),
        (&[('D', 'Q', Above)], 'D', Under, 'B', "ZYXECBDAQ"),
    ] {
        let mut grouped = Grouped::new(links);
        assert_eq!(
            grouped.order_group(window, place, relative),
            expected,
            "{links:?}"
        );
    }
    // A child on top of its higher level comes down to the bottom of it, next to the parent.
    let mut grouped = Grouped::new(&[('B', 'Z', Above)]);
    assert_eq!(grouped.order_group('B', Over, 'D'), "YXZEBDCAQ");
}

#[test]
fn a_level_set_while_ordered_out_counts_when_the_window_comes_back() {
    use WindowLevel::{BackstopMenu, Floating, Normal};
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let [low, one, two, high] = [BackstopMenu, Normal, Normal, Floating]
        .map(|at| add_window_quietly(&mut server, a, "W", at, rect(0, 0, 100, 100)));
    for (to, expected) in [
        (Floating, [low, two, high, one]),
        (BackstopMenu, [low, one, two, high]),
    ] {
        let _ = transaction(&mut server, a, &[txn_order(one, OrderPlace::Out)]);
        let _ = send(&mut server, a, level(one, to));
        // Still out.
        assert_eq!(stack(&server), [low, two, high]);
        let _ = transaction(&mut server, a, &[txn_order(one, OrderPlace::Above)]);
        assert_eq!(stack(&server), expected);
    }
}

#[test]
fn a_new_window_goes_below_a_floating_one_that_is_already_there() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let square = rect(0, 0, 100, 100);
    let floating = add_window_quietly(&mut server, a, "F", WindowLevel::Floating, square);
    let normal = add_window_quietly(&mut server, a, "N", WindowLevel::Normal, square);
    assert_eq!(stack(&server), [normal, floating]);
}

#[test]
fn a_status_registration_and_a_menu_extra_title_restack_the_window() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let square = rect(0, 0, 30, 24);
    let menu = add_window_quietly(&mut server, a, "Menu", WindowLevel::MainMenu, square);
    let item = add_window_quietly(&mut server, a, "Item", WindowLevel::Normal, square);
    let extra = add_window_quietly(&mut server, a, "Extra", WindowLevel::Normal, square);
    let normal = add_window_quietly(&mut server, a, "Normal", WindowLevel::Normal, square);
    assert_eq!(stack(&server), [item, extra, normal, menu]);
    let _ = send(&mut server, a, status_item(item.1.0, true));
    assert_eq!(stack(&server), [extra, normal, menu, item]);
    let title = ClientMessage::Title {
        wid: extra.1,
        title: "com.apple.menuextra.clock".to_string(),
    };
    let _ = send(&mut server, a, title);
    assert_eq!(stack(&server), [normal, menu, item, extra]);
    // A status item keeps its level, so a level message does not move it.
    let _ = send(&mut server, a, level(item, WindowLevel::Normal));
    assert_eq!(stack(&server), [normal, menu, item, extra]);
    assert_eq!(level_of(&mut server, a, item).0, WindowLevel::Status);
}

#[test]
fn a_list_of_orders_applies_each_entry_in_order() {
    let mut server = server();
    let (a, _) = connect(&mut server, 10);
    let normal = WindowLevel::Normal;
    let one = add_window_quietly(&mut server, a, "1", normal, rect(0, 0, 100, 100));
    let two = add_window_quietly(&mut server, a, "2", normal, rect(0, 0, 100, 100));
    let three = add_window_quietly(&mut server, a, "3", normal, rect(0, 0, 100, 100));
    let _ = transaction(
        &mut server,
        a,
        &[
            txn_order(one, OrderPlace::Above),
            txn_order(two, OrderPlace::Above),
            txn_order(one, OrderPlace::Above),
            txn_order(three, OrderPlace::Out),
        ],
    );
    assert_eq!(stack(&server), [two, one]);
}

#[test]
fn a_window_can_be_ordered_directly_above_or_below_another_connections_window() {
    let (mut server, a, b, [document, sheet, extra], other) = sheet_setup();
    let place = |window: WindowKey, place| Operation::Order {
        wid: window.1,
        place,
        relative: other.1,
    };
    // The stack is [document, sheet, extra, other]; A puts the document directly above B's window.
    let _ = transaction(&mut server, a, &[place(document, OrderPlace::Above)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    let _ = transaction(&mut server, a, &[place(extra, OrderPlace::Below)]);
    assert_eq!(stack(&server), [sheet, extra, other, document]);
    let _ = transaction(&mut server, a, &[place(sheet, OrderPlace::Above)]);
    assert_eq!(stack(&server), [extra, other, sheet, document]);
    let _ = b;
}
