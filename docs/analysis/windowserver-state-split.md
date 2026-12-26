# Spec: split the state of `WindowServer` into owned parts

**Status:** draft, December 26, 2026, written against `4d45130`. This is a work order, not lasting documentation: the last commit deletes it, after moving what stays true to [`RUST_STYLE.md`](../RUST_STYLE.md) and [`HANDOFF.md`](../../HANDOFF.md).

## Goal

`WindowServer` in `sugarplum-windowserver-base` has 29 fields, all `pub(crate)`, and about 195 methods in 27 files. Any handler can change any of it, and some rules are only comments: "written only by `change_level`", "ranges never overlap". Give state that has a rule or a cleanup to protect an owner with private fields, so that the compiler keeps the rule.

`WindowServer` stays as the coordinator. What spans several parts, such as activating an app or releasing a window, stays a method of it.

**No behavior changes.** Replies, events and their order, redraws and log lines stay as they are, with the two exceptions in [commit 7](#7-the-single-fields).

### Not in scope

- A plugin system, runtime registration, or a trait that all parts implement.
- New crates. `Scene` is written so that it could become one, but whether it should is a later decision.
- Changes to `Handler`, `Cx`, `dispatch!`, the protocol crates or the socket messages.
- Parity fixes. If you find a bug, report it; don't fix it here.

## Result

The fields of `WindowServer` afterwards, 20 in all:

| Field | Now | Change |
| --- | --- | --- |
| `scene: Scene` | `windows`, `stacking`, `groups`, `next_surface` | New |
| `focus: Focus` | `key_focus`, and `active`, `key_focus`, `pending_click` of `Connections` | New |
| `structural_regions: StructuralRegions` | `structural`, `next_structural_id`, and `structural_ranges` of `AppConnection` | New |
| `hot_keys: HotKeys` | `disabled_hot_keys`, and `special_keys` of `SessionState` | New |
| `cursors: Cursors` | `cursors`, `cursor_seed` of `SessionState` | New |
| `session: SessionState` | `session`, `session_user`, `universal_owner`, `dock_place` | Gains three, loses what moves to `hot_keys`, `cursors` and `spaces` |
| `spaces: Spaces` | `spaces`, and `spaces_listener`, `switch_space_on_activation` of `SessionState` | Gains two |
| `keyboard: Keyboard` | `keyboard`, `key_translation` | Gains one |
| `connections: Connections` | `connections`, `next_service_request`, `unread_opcodes` | Gains two, loses the focus |
| `memory: Memory` | The same | Closes `scoreboards` |
| `config`, `backings`, `pointer`, `background`, `menu_bars`, `status_items`, `display_description`, `color_spaces`, `front_reports`, `clock` | The same | None |

`session_user` goes to `SessionState` and not to `Config`: that way `WindowServer::new` keeps its signature, and no test or backend that builds a `Config` changes.

## Rules for every part

1. **Fields are private** to the part's module. A plain record without rules, such as `Cursors`, may keep public fields.
2. **A part knows no other part.** It takes no `WindowServer`, `Outgoing`, `Event` or `Backings`. It returns what changed, and `WindowServer` decides who is told, what is redrawn and which pixels are dropped.
3. **A part knows no status codes.** It returns `Option`, `bool` or a small error type, and the handler picks the `Reason` and the status, as with `ColorSpaces` today.
4. **Cleanup is a method of the part:** `forget_connection(client)` and, where it applies, `forget_window(wid)`.
5. **The public API of `WindowServer` stays.** `crates/windowserver` and `crates/windowserver-base/tests/` use only that, so no file in `tests/` changes in any commit. If one has to, stop and report it.
6. **Log lines keep their level, message, fields and field order.** The VM harness reads several of them, such as `window created`, `window ordered`, `window released` and `app activated`. The module path in a line may change.

## `Scene`

Which windows exist, what they look like and how they are ordered. It knows a window's owner as data (`ConnectionId`), but not whether that connection is open.

### Files

```
src/scene.rs                   Scene
src/scene/window.rs            from window.rs
src/scene/window/              from window/ (attributes.rs, client_backing.rs)
src/scene/stacking.rs          from stacking.rs
src/scene/groups.rs            from groups.rs
src/scene/surfaces.rs          from surfaces.rs
src/scene/transform.rs         from transform.rs
```

The re-exports in `lib.rs` keep their names. The compositor's `Scene<T>` in `crates/windowserver/src/scene.rs` is a texture cache that draws this scene: rename it `SceneRenderer<T>` and leave the file where it is.

### Interface

A sketch: the names and what each returns are fixed, the rest is up to the coder.

```rust
#[derive(Default)]
pub(crate) struct Scene {
    windows: Windows,
    stacking: Stacking,
    groups: OrderingGroups,
    next_surface: SurfaceId, // starts at 1, so write Default by hand
}

/// What a change of a window's size or resolution did to its pixels.
pub(crate) struct SizeChange {
    /// Its frame no longer fits and is forgotten: the caller unmaps its pixels.
    pub frame_dropped: bool,
    /// Its size in pixels, if that is another one now.
    pub pixels: Option<PixelSize>,
}

impl Scene {
    // A window's life.
    fn create(&mut self, owner: ConnectionId, pid: Pid, rect: DesktopRect) -> Option<WindowId>;
    fn remove(&mut self, key: WindowKey) -> Option<Window>;
    fn remove_owned_by(&mut self, owner: ConnectionId) -> Vec<Window>;

    // Lookup.
    fn get(&self, key: WindowKey) -> Option<&Window>;
    fn get_mut(&mut self, key: WindowKey) -> Option<&mut Window>;
    fn find(&self, wid: WindowId) -> Option<&Window>;
    fn contains(&self, key: WindowKey) -> bool;
    fn iter(&self) -> impl Iterator<Item = &Window>;
    fn iter_mut(&mut self) -> impl Iterator<Item = &mut Window>;

    // Geometry. None if there is no such window.
    fn move_to(&mut self, key: WindowKey, origin: DesktopPoint) -> Option<DesktopRect>;
    fn resize(&mut self, key: WindowKey, size: DesktopSize) -> Option<SizeChange>;
    fn set_resolution(&mut self, key: WindowKey, to: PixelScale, display: DisplayConfig) -> Option<SizeChange>;

    // Order.
    fn order(&mut self, key: WindowKey, place: OrderPlace, relative_to: WindowId) -> bool;
    fn place_attached(&mut self, parent: WindowKey);
    fn raise(&mut self, key: WindowKey);
    fn raise_all_of(&mut self, pid: Pid) -> usize;
    fn set_own_level(&mut self, key: WindowKey, level: WindowLevel);
    fn set_system_level(&mut self, key: WindowKey, level: WindowLevel);
    fn change_level(&mut self, key: WindowKey, level: WindowLevel);

    // Ordering groups.
    fn attach(&mut self, parent: WindowKey, child: WindowKey, ordering: GroupOrdering) -> bool;
    fn detach(&mut self, key: WindowKey);
    fn leave_group(&mut self, key: WindowKey);
    fn descendants(&self, key: WindowKey) -> Vec<WindowKey>;
    fn group(&self, key: WindowKey) -> Vec<WindowKey>; // bottom to top

    // What is on screen: the methods of Stacking of the same names, without the `windows` argument.
    fn visible(&self) -> impl DoubleEndedIterator<Item = &Window>;
    fn drawn_below_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window>;
    fn drawn_above_menu_bar(&self) -> impl DoubleEndedIterator<Item = &Window>;
    fn listing(&self) -> Vec<(&Window, &'static str)>;
    fn front_to_back(&self) -> Vec<&Window>;

    // Fades.
    fn fading(&self) -> bool;
    fn tick(&mut self, now: HostTime) -> bool;
}
```

The methods of `operations/surfaces.rs` and `operations/appearance.rs` touch nothing but a window, so they become methods of `Scene` with the same names and both files go. Put them in `scene/surfaces.rs` and `scene/appearance.rs`.

### Private fields of `Window`

`level`, `own_level`, `ordered`, `owner`, `rect` and `resolution` become `pub(super)`, which is visible in `scene` only. Code outside reads them through the getters that exist: `level()`, `is_ordered_in()`, `owner()`, `rect()`, `resolution()`. `start_fade` and `end_fade` become `pub(super)` too. `Window::own_level()` keeps its meaning.

The other fields stay `pub(crate)` and are changed through `get_mut`. No rule depends on them, or, as with `backing_size` and `generation`, the rule is about `Backings`, which the scene does not know.

### What stays in `WindowServer`

- **The menu bar filter.** `visible_windows`, `drawn_*`, `front_window` and `window_at` skip the windows that `menu_bars` names as bar images (`is_bar_image`). `Scene::visible` does not know of them.
- **Hit testing**, which reads pixels (`Backings`).
- **Status item rules:** a status item keeps its level and place. `set_window_level` and `move_window` check that before they call the scene. `register_status_item` calls `change_level`, not `set_own_level`.
- **`fx.redraw`**, set where it is now.

### Order that must not change

- **`resize_window`:** unmap the pixels if `frame_dropped`, lay out the status items if it is one, then push `Event::WindowResized` if `pixels` is set. The layout's events come first.
- **`order_window`:** find out whether the window is the active front one before `Scene::order`, and pass the focus on after it.
- **`order_group`:** for `OrderPlace::Out`, order out the window and then each of its descendants through `WindowServer::order_window`, because each may move the focus. For any other place, `Scene::order` and `Scene::place_attached` are enough: no focus moves.
- **`Scene::create`:** the window goes to the top of the default level, as now.

### One path for a window that goes

`release_window` and `remove_connection` each repeat the cleanup for a window. Both call this instead:

```rust
/// A window left the scene: forget what the other parts keep about it.
fn forget_window(&mut self, win: Window, fx: &mut Outgoing) {
    let key = win.key();
    self.spaces.forget_window(key.1);
    self.backings.discard(key);
    self.status_items.remove(key);
    self.focus.forget_window(key); // forget_input_focus until commit 4
    fx.events.push(Event::WindowReleased(Box::new(win)));
}
```

- `release_window` asks before the removal whether the window is a status item and whether it is the active front one, because it lays out the bar and passes the focus on afterwards.
- `remove_connection` still lays out the bar once, after all windows are gone.
- New for `remove_connection`: it forgets the key window and the pending click of a window that goes. Nothing shows it, because both are ignored today when their window is gone, and window numbers are never used twice.
- Structural regions and memory objects are still dropped in `window_released`, when the event is handled.

## `Focus`

Which app is in front and who gets the keys. In `src/focus.rs`; `KeyFocusStack` stays in `key_focus.rs`.

```rust
#[derive(Default)]
pub(crate) struct Focus {
    /// The front app: it has the menu bar and, unless one of the others says otherwise, the keyboard.
    active: Option<Pid>,
    /// A window whose app gets the keys although it is not the front one.
    key_window: Option<WindowKey>,
    /// The window of a left press whose activation has not happened yet.
    pending_click: Option<WindowKey>,
    /// The connections that took the keys.
    taken: KeyFocusStack,
}

impl Focus {
    fn active(&self) -> Option<Pid>;
    /// Make an app the front one, and forget the key window. The one before it, or `None` if it was in front already.
    fn activate(&mut self, pid: Pid) -> Option<Option<Pid>>;
    /// The front app is gone. The key window stays.
    fn front_left(&mut self);

    fn key_window(&self) -> Option<WindowKey>;
    fn click(&mut self, key: WindowKey, prevents_activation: bool);

    fn wait_for_click(&mut self, key: Option<WindowKey>);
    fn take_pending_click(&mut self) -> Option<WindowKey>;
    fn take_pending_click_on(&mut self, key: WindowKey) -> bool;
    fn forget_window(&mut self, key: WindowKey);

    // The KeyFocusStack methods, with `active` passed in here instead of by each caller.
    fn taker(&self) -> Option<ConnectionId>;
    fn taken_by(&self, client: ConnectionId) -> usize;
    fn take(&mut self, client: ConnectionId, options: KeyFocusOptions) -> (KeyFocusId, Vec<KeyFocusNotice>);
    fn release(&mut self, client: ConnectionId, id: KeyFocusId) -> Option<Vec<KeyFocusNotice>>;
    fn release_all(&mut self) -> Vec<KeyFocusNotice>;
    fn forget_connection(&mut self, client: ConnectionId) -> Vec<KeyFocusNotice>;
}
```

- `click` sets the key window for a window that prevents activation, or clears it if that app is in front already. For any other window it clears the key window, and the caller then activates the app.
- `front_left` must **not** clear the key window: a panel above the Dock's level can keep the keys when no other app can be in front. `remove_connection` behaves this way today.
- `WindowServer::key_focus_window` keeps its check that the window is ordered in, because `Focus` does not know the scene.
- `WindowServer::activate` stays, with its order: focus, notices, menu bar owner, status layout, activation events.

## `StructuralRegions`

In `src/structural_regions.rs`, beside `StructuralRegion`.

```rust
pub(crate) struct StructuralRegions {
    regions: BTreeMap<StructuralRegionId, StructuralRegion>,
    /// The ids each connection reserved. They never overlap, so an id names one connection's region.
    reserved: BTreeMap<ConnectionId, Vec<Range<StructuralRegionId>>>,
    next_id: StructuralRegionId, // starts at 1
}

pub(crate) enum ReserveError {
    /// There are not that many ids left.
    Exhausted,
    /// The connection would have more than `MAX_RESERVED_STRUCTURAL_IDS`.
    Limit,
}

impl StructuralRegions {
    fn reserve(&mut self, client: ConnectionId, count: u32) -> Result<StructuralRegionId, ReserveError>;
    fn has_reserved(&self, client: ConnectionId, id: StructuralRegionId) -> bool;
    /// `Err` with how many it has, if the connection may have no more. An id that is used again replaces its region.
    fn insert(&mut self, id: StructuralRegionId, region: StructuralRegion) -> Result<(), usize>;
    fn get(&self, id: StructuralRegionId) -> Option<&StructuralRegion>;
    /// The region, if it is this connection's own.
    fn owned_mut(&mut self, client: ConnectionId, id: StructuralRegionId) -> Option<&mut StructuralRegion>;
    fn remove(&mut self, client: ConnectionId, id: StructuralRegionId);
    fn iter(&self) -> impl Iterator<Item = (StructuralRegionId, &StructuralRegion)>;
    fn forget_connection(&mut self, client: ConnectionId);
    fn forget_window(&mut self, wid: WindowId);
}
```

- `reserve` treats a count of 0 as 1 and checks for `Exhausted` before `Limit`. A refused request takes no ids.
- `AddStructuralRegionOfType` keeps the order of its checks, which is Big Sur's: reserved id, window exists, window is the sender's, shape size, region limit. The two about windows stay in the handler.
- `TrackingRegionSetForceConfig` lets every connection of the region's process change it, so it uses `get` and keeps its own check.
- `AppConnection::structural_ranges` goes. A socket is bound to an app once, so the ranges live as long as before.

## `HotKeys` and `Cursors`

- **`HotKeys`** in `src/hot_keys.rs` holds `disabled` and `special`, with `set_enabled`, `is_enabled`, `special_key`, `register_special`, `remove_special` and `forget_connection`. The table of default keys (`default_hot_key`, now nested in `skylight/connection/helpers.rs`) moves there as a free `const fn`, because it reads no state. What maps a missing default to a refusal stays in the helpers. The hot keys of one app stay on `AppConnection`: they go with it, and no rule spans connections.
- **`Cursors`** in `src/cursors.rs` holds the session's `names` and the `seed`, both public, with `knows(name)`, which includes the system's cursors, and `count_taken()`, which moves the seed on. `RegisterCursorImages` keeps its one limit check for both sets of names.

## What goes with a connection

`WindowServer::disconnect` tells all plain parts in one place. The pattern names every field and has no `..`, so a new field does not compile until someone decides what happens to it:

```rust
let Self {
    memory, structural_regions, hot_keys, session, spaces, background,
    // These also change what clients are told or what is drawn: see `disconnect` and `remove_connection`.
    front_reports: _, connections: _, focus: _, menu_bars: _, scene: _, status_items: _,
    // Nothing in these belongs to a connection.
    config: _, backings: _, pointer: _, keyboard: _, cursors: _,
    display_description: _, color_spaces: _, clock: _,
} = self;
memory.forget(client);
structural_regions.forget_connection(client);
hot_keys.forget_connection(client);
session.forget(client);
spaces.forget_connection(client);
background.remove_client(client);
```

It runs after `front_report_client_left` and before `client_backing_presenter_left` and `remove_connection`. Today `spaces`, `background`, `universal_owner` and `dock_place` are cleaned up in `remove_connection`, so only for a connection that has a process:

- `spaces` and `background`: only such a connection can have anything in them. The Spaces listener can be any connection, and `session.forget` already clears it for any.
- `universal_owner` and `dock_place`: `SetUniversalOwner` and `SetDockRectWithReason` don't ask for a registered connection, so a socket without a process, such as the relay's control socket, can set them, and they stay when it closes. From now on they go with it, as their documentation already says.

The order in `remove_connection` stays: connection, key focus, menu bar, windows, status layout, `ProcessLeft`, next front app.

## Commits

Each builds and passes the tests of `sugarplum-windowserver-base` on its own. The line counts are guesses; if one goes far past 500 changed lines, not counting moved code, split it.

### 1. Move the files

The moves under `scene/` and the rename to `SceneRenderer`. Only paths, imports and visibility change. Update the link to `stacking.rs` in [`bigsur-reference-audit.md`](../bigsur-reference-audit.md).

### 2. Introduce `Scene`

The struct, its methods and their tests; all uses of `windows`, `stacking`, `groups` and `next_surface` go through it. `operations/surfaces.rs` and `operations/appearance.rs` go.

### 3. Close `Scene`

The private fields of `Window`, and the one path for a window that goes.

### 4. `Focus`

### 5. `StructuralRegions`

### 6. `HotKeys` and `Cursors`

### 7. The single fields

The user, universal owner and Dock's place to `SessionState`; the Spaces listener and preference to `Spaces`; the key translation to `Keyboard`; the service request number to `Connections`, with a method that queues a request and says whether there was room; the pattern in `disconnect`. `clock` stays and gets `advance_clock(now)` for the three places that take the later of two times.

**`Memory::scoreboards`** is the one field of an existing part that has something to clean up and is still open: `skylight/shmem/helpers.rs` reads it, adds to it and changes its entries. Make it private, and `Scoreboard` too, behind three methods:

```rust
/// The page of the scoreboard made on a socket.
fn scoreboard(&self, client: ConnectionId) -> Option<PortHandle>;
/// Keep the scoreboard made on a socket, which holds the pointer at `cursor`.
fn add_scoreboard(&mut self, client: ConnectionId, page: PortHandle, cursor: CursorLocation);
/// Note that the pointer is at `cursor`. Returns the scoreboards that held another place, in connection order: the caller writes to them.
fn move_cursor(&mut self, cursor: CursorLocation) -> Vec<(ConnectionId, PortHandle)>;
```

`WindowServer` still makes the page and writes to it, before `add_scoreboard`, and the writes still go ahead of everything else in `Outgoing`.

**Two things change here.** Name both in the commit message:

- `unread_opcodes` moves to `Connection`, beside `unhandled`: an operation we can't read is logged at `warn` once for each connection instead of once for the session. No harness script reads that line.
- The universal owner and the Dock's place go with their connection even if it has no process ([why](#what-goes-with-a-connection)).

### 8. Documentation

- [`RUST_STYLE.md`](../RUST_STYLE.md): in rule 1, what `scene/` holds. The [rules for every part](#rules-for-every-part) are there already, as rule 14: check that they still fit.
- [`HANDOFF.md`](../../HANDOFF.md): the "Code layout" entry and the runs.
- Delete this file.

## Tests

- **Unchanged and passing:** everything in `crates/windowserver-base/tests/`, including the replays of recorded sessions. They are the proof that behavior stayed the same.
- **Moved with their code:** the unit tests of the moved files. Those that set `ordered` or `level` directly still can, inside `scene`.
- **New, one or more for each:**
  - `Scene`: removing a window takes it out of the stack and its group; the stack is sorted by level after each way to change a level; `resize` and `set_resolution` report `SizeChange` correctly, also for the size a window already has.
  - `Focus`: activating the app that is in front changes nothing; activating another forgets the key window, and `front_left` does not; a window that goes takes the key window and pending click with it.
  - `StructuralRegions`: ranges never overlap, `Exhausted` comes before `Limit`, a refused request takes no ids, only the owner changes or removes a region, and both `forget` methods.
  - `HotKeys`: a closed connection's special keys go, and what is turned off stays off.
  - `Memory`: `move_cursor` names each scoreboard once for a new place and none for the same one, and not that of a closed socket.
  - `disconnect`: a connection that has something in every part leaves nothing behind, and one without a process leaves no universal owner or Dock's place.

## Checks

1. While working: `cargo test --target x86_64-apple-darwin -p sugarplum-windowserver-base` after each commit.
2. On the tree of the last commit: `just check`, `just build-windowserver --check` and `just test-linux`.
3. The `rust-style-checker` agent on the whole range.
4. One `just vm-test paired` run on the final build, as for any change to the compositor, following [`VM_TESTING.md`](../VM_TESTING.md). No `suite`.

## Done

- `WindowServer` has the 20 fields above, and no loose id counter.
- Nothing outside `scene/` can write a window's level, order, owner, frame or resolution.
- In `scene.rs`, `scene/`, `focus.rs`, `structural_regions.rs`, `hot_keys.rs` and `cursors.rs`, no code names `WindowServer`, `Outgoing`, `Event` or `Backings`. Links in comments may.
- No file in `crates/windowserver-base/tests/` changed.
- The checks above pass, and `paired` is `ok` with `BINARIES CURRENT`.
