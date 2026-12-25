# Audit: what to recheck against real Big Sur

Status: written December 20, 2026, from the code at `1481541`, and brought up to date the same day with the native menu tracking merge (`958032a`, #60). That merge closed the menu bar rows and changed the code behind several others; finished rows were deleted and the rest describe main. On December 20 the existing launch traces were read against the rows below, the paired scenario was repeated on the reference VM, and the T-4 recordings were read against the event and keyboard rows (E-7, E-10 and E-11 closed; the others narrowed). On December 21 the activation rows A-3 to A-5 and the ordering rows O-1 to O-5 were checked and closed, and K-1 with the key field fixes. It is a work list: delete each item once it is checked, and move the facts it produces to [`docs/internals/`](internals/README.md) with a **[mac]** tag. Delete this file when the list is empty.

Tracked in [#71](https://github.com/ALinuxPerson/sugarplum/issues/71): its sub-issues are the four probe upgrades (#72 to #75) and one issue per section below (#76 to #90, in section order). Tick a check off in its issue when you delete its row here.

## Why

Until December 19 the only evidence about macOS behavior came from Apple's binaries (**[binary]**) and from our own Darling runs (**[run]**), which show what Apple's apps *accept*, not what Apple's WindowServer *does*. Much of SkyLight and `sugarplum-windowserver` was therefore designed to make an app pass a test, and the design choices were never compared with the real thing. The Big Sur 11.7.11 reference VM (SIP and AMFI off; folders and logins in the gitignored `DEVELOPMENT_VM.md`) and the [macOS probe and SkyLight tracer](../harness/macos-probe/README.md) now make that comparison possible. The first day of tracing (menu bar, menu tracking, owner and status layout, fades) already overturned several assumptions; see [Menu bar tracking on real macOS](internals/events-and-menus.md#menu-bar-tracking-on-real-macos).

This audit lists every place, found by reading the code, where SkyLight, WindowServer or a shim decides something that real macOS might decide differently, and says how to check each one on the VM.

## How to read it

Each item has an ID, what we do now (with the file), what is known, and the check to run. Known status is one of:

- **guess**: chosen by us with no evidence, or to make a test pass.
- **run**: seen in a Darling run only. Shows what an app tolerates, not what macOS does.
- **binary**: read from Apple's binary; the run-time behavior is still unseen.
- **mismatch**: real macOS was already seen to do something else. The fix may already be planned.

Priority:

- **P0**: shapes current work: what is left of menu bar work (#60, #62, #67, #68), events, activation and ordering.
- **P1**: state every app sees (stacking, focus, event fields, status items, Dock, displays). Wrong answers cause subtle bugs in later apps.
- **P2**: matters only for later goals (multiple displays, Spaces, cursors, GPU), or is a diagnostic.

Line numbers drift, so items name files and functions. All paths are relative to the repository root.

## Caveats about the reference

- **Software rendering.** The VM boots with `GPU=off` (std VGA, 1280×800). This matches what our stack sees, but some paths differ from real hardware: `kSLSMenuBarReduceTransparency` came out 1 without the user setting it, and the translucent menu bar keys were never sent. Note which boot was used with each result; use `vm-up.sh --vm bigsur -- --gpu` only when hardware behavior is the question.
- **One display.** Every multi-display question (inactive menu bars, display lists, `SLGetDisplaysWithRect`) needs a second virtual display first. A QEMU second head is untested.
- **`-NSWindowHostsLayersInWindowServer NO`.** Every one of our runners and the RunningBoard replacement pass it (item S-1). Real apps run without it, so AppKit hosts layers in WindowServer and calls a different set of `SLS*` surface and context functions. A trace taken without the argument describes a different path from ours. For each surface or flush question, trace both ways.
- **SIP and AMFI off, debugger attached.** DTrace and lldb slow the traced process; the menu timings show warm software-rendered numbers alongside slower DTrace-attached ones. Quote warm, untraced timings for budgets.
- **Our apps run as `alp` in a Sugarplum session; the VM runs loginwindow's real session.** Session, audit and launchd facts (L-*) depend on that difference.
- **Posted events are not hardware events.** The probe's `post` (and so `scenario.sh`) creates events with `CGEventCreate*` and posts them at the HID tap. They carry whatever the poster set: the click state, flags with no left/right device bits, the default source's keyboard type and the poster's own key string. They also have no event number, no deltas, and no system-defined event before a press. What WindowServer adds on delivery (routing fields, window, connection, timestamp) and what AppKit reads are real. Fields that hardware fills in need host-driven input (T-5); the menu tracking traces used it.

## Tooling the audit needs first

All four probe upgrades are done (T-3 and T-4 on December 20, below). The tracer now wraps every function Big Sur's SkyLight exports (1485) and runs under Darling too, and [`trace-diff.py`](../harness/macos-probe/trace-diff.py) compares two traces: see [macos-probe](../harness/macos-probe/README.md). Traces of a launch of Calculator, TextEdit, Finder and Dock on the VM are in `logs/vm/bigsur/trace-2026-12-20/`; Darling traces with their diffs are in `logs/vm/trace-darling-2026-12-20/` (Calculator mode) `logs/vm/trace-darling-paired-2026-12-20/` (paired: Calculator and TextEdit) and `logs/vm/trace-darling-finder-dock-2026-12-20/` (the `finder` and `dock` modes, which now take `SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1` too). What the launch traces settled is in [SkyLight windows](internals/skylight-windows.md#which-skylight-functions-apps-call-at-launch) and [Events and menus](internals/events-and-menus.md#window-levels-and-ordering-through-transactions) and [Finder and Dock](internals/finder-and-dock.md#dock); the rows below say what is left. In those four launches Apple's apps called 236 SkyLight functions, 127 of which we do not export. The Big Sur traces are a launch and a few idle seconds; the Darling ones also have the runners' clicks, keys, resize and menus, so most of the paired diff is scenario noise. Scenario checks need the same scenario on both sides: run the paired steps on the Big Sur VM with the probe next. Checks below that name T-1 or T-2 mean this tracer and this diff.

| ID | Work | Why |
| --- | --- | --- |
| T-3 | **Dump WindowServer's view.** The probe's `windows` command already reports number, owner, layer, bounds, alpha, `onscreen` and `store_type`. Add `SLSGetWindowLevel`, tags and `SLSWindowIsOrderedIn`, in stacking order, and the same snapshot from our server through a new debug IPC op. Done December 20: `probectl.py windows --all --detail`, `OP_WINDOW_LIST` ([`sugarplum-vm-window-list.py`](../harness/tests/sugarplum-vm-window-list.py)) and [`window-diff.py`](../harness/macos-probe/window-diff.py). | Stacking, level and visibility questions become a diff of two lists. |
| T-4 | **Event tap per scenario.** The `tap_start` command already logs all fields. Record a fixed set of scenarios (click, double click, drag, key with modifiers, dead key, scroll, menu open, sheet, modal) and keep the JSON as golden files under `logs/vm/bigsur/`. | Event field and routing checks (E-*) compare against fixed references. Done December 20: [`scenario.sh`](../harness/macos-probe/scenario.sh) records them (sheet and modal through the probe's own `test` scenarios); taps and a TextEdit trace of each are in `logs/vm/bigsur/scenarios-2026-12-20/t4-trace-2/`. The session tap shows what was posted; the delivered events with their fields are in the app's trace (`SLEventCreateNextEvent`). Read against the E and K rows on December 20: [Event fields on delivery](internals/events-and-menus.md#event-fields-on-delivery). |
| T-5 | **Host-driven input for scenarios** (#93). Not started. Drive the Big Sur VM's virtual mouse and keyboard from the Mac (QMP `input-send-event` on the VM's `qmp.sock`) instead of `CGEventPost`, so events take the hardware path through IOHIDFamily and WindowServer. Let `scenario.sh` choose either source. | Posted events lack the fields hardware fills in (see the caveat above). This is what remains of E-1, E-2, E-6, E-8, E-12, K-2 and K-3. |
| T-6 | **The probe on Sugarplum** (#98). Not started. Run `SugarplumProbe.app` under Darling on the Debian VM against our SkyLight and WindowServer, so the same commands and scenarios run on both systems and their replies can be diffed. Event posting, taps and accessibility need extra work there. | Shows what our WindowServer does, not only what Apple's apps tolerate; audit rows become regression tests. |

Record facts, not Apple code: summaries go into the internals notes as their README requires; traces stay in gitignored `logs/vm/bigsur/`.

## Priority summary

| Priority | Items |
| --- | --- |
| P0 | A-1 and A-2 (activation events and keys without an active app), E-1 to E-5 (event fields and routing), M-3 and M-4 (menu window properties and repaint) |
| P1 | W-1 to W-7 (window creation and stacking), E-6, E-8, E-9, E-12, K-2 to K-4 (keyboard), M-5 (menu backdrop), ST-1 to ST-4 (status items), D-1 to D-6 (display, Dock), R-1 to R-5 (rendering and flush), N-1 (notification procs), S-1 to S-4 (launch arguments and environment), L-1 to L-4 (RunningBoard and LaunchServices) |
| P2 | SP-1 to SP-5 (Spaces), C-1 (cursor), D-7 to D-9, X-1 to X-6 (other shims), IDs and limits (W-8) |

## Rows by side, for goals 27 and 28

[Goal 27](roadmap-backlog.md#27-apples-skylight-as-the-client) (#101) replaces the Rust SkyLight overlay with Apple's SkyLight, which talks to `sugarplum-windowserver` in Big Sur's own Mach messages, and keeps one override for pixels. [Goal 28](roadmap-backlog.md#28-apples-render-server-behind-windowserver) (#102) then removes that override. So every row is still worth checking, but where a fix should go depends on its side:

| Side | What goal 27 does to it | Rows |
| --- | --- | --- |
| **Server** | Decided in `sugarplum-windowserver-base`. Goal 27 keeps the handlers and calls them from Apple's messages, so a fix made now carries over. | W-1, W-3, W-4, W-7, W-8, A-1, E-1, E-2, E-3, E-6, E-8, E-12, ST-1, ST-4, D-4, D-6, SP-1 to SP-5, C-1 |
| **Overlay, answered by the server later** | Decided in the Rust overlay today. Under goal 27 Apple's SkyLight asks WindowServer instead, so the check says what the server must do or reply. Record the facts now. The overlay is a pinned build whose source was removed on December 23, so it gets no fixes. | W-2, W-5, W-6, W-9, A-2, E-4, E-5, E-9, K-2, K-3, K-4, M-3, ST-2, ST-3, D-1, D-2, D-3, D-5, D-7, D-8, D-9, N-1, N-2, N-3 |
| **Overlay only** | Apple's SkyLight does this itself, so the row goes away with the overlay. Check only for a runner. | A-6, N-4 |
| **Pixel path** | Stays with goal 27's `SLSSetWindowLayerContext` override and readback, and is replaced in goal 28 by Apple's render server. Their checks are goal 28's inventory. | S-1, M-4, M-5, R-1 to R-5 |
| **Outside SkyLight** | Launch path, session and shims. Goal 27 does not touch them. | N-5, S-2 to S-4, L-1 to L-4, X-1 to X-6 |

The SkyLight tracer records `SLS*` calls, not the Mach messages under them; goal 27's inventory adds the message level. T-6 stays useful after the switch: the probe then runs on Apple's SkyLight against our server.

---

## 1. Window ordering and transactions

AppKit sets levels and orders windows through SkyLight transactions, not through `SLSSetWindowLevel` and `SLSOrderWindow` **[mac]**. O-1 to O-5 were checked on December 21 ([Ordering on real macOS](internals/events-and-menus.md#ordering-on-real-macos)). Since `3296853` (#99) SkyLight buffers each transaction and WindowServer applies it at the commit and keeps the ordering groups; showing windows only once ordered in is #100.

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |

## 2. Windows, shapes and stacking

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| W-1 | P1 | **Stacking tiers** ([`stacking.rs`](../crates/windowserver-base/src/stacking.rs) `visible`): windows below the Dock level, then the Dock, then the server's menu bar (window 3), then everything above the Dock. Inside a tier, order is insertion and order-request order, **not level**: a Floating window ordered below a Normal one draws under it. | guess | T-3 with windows at levels 0, 3, 8 (modal panel), 20, 24, 25, 101: order a higher-level window below a lower one with `SLSOrderWindow(…, -1, rel)` and read back the order. Real WindowServer is expected to sort by level first. |
| W-2 | P1 | **Regions become bounding boxes** at create and reshape (`region_bounds` in [`windows.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight-ffi/src/windows.rs)); the opaque shape, weighting and the two extra regions of `SLSShapeWindowInWindowCoordinates` are dropped. Hit testing treats every window as its rectangle except the Dock, which passes clicks through transparent pixels ([`window.rs`](../crates/windowserver-base/src/window.rs)). | guess | Trace the regions AppKit passes for a rounded window, a menu and the Dock (log the rectangles via `CGSRegionEnumerator`). Click just inside the rounded corner of a window and in a transparent part of the Dock: which window gets the press? This decides whether hit testing needs shapes rather than alpha. |
| W-3 | P1 | Server: an origin off the desktop on either axis becomes **120** (`OFF_SCREEN_PLACEMENT`, [`operations/windows.rs`](../crates/windowserver-base/src/operations/windows.rs)). | guess | Create a probe window at (−500, −500) and at (5000, 0): does WindowServer keep the origin? Then decide whether the clamp belongs in AppKit-facing code or nowhere. |
| W-4 | P1 | Server turns a `Retained` backing into `Buffered`; SkyLight defaults unknown windows to Buffered. | guess | `windows` reports `store_type` for every window: record the values for ordinary windows, menu bar image windows (known to differ **[mac]**) and menus. |
| W-5 | P1 | A window without a region gets **240×320** at the origin ([`skylight/window.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/window.rs) `DEFAULT_SIZE`), and `SLSGetWindowSize` falls back to it on failure. | guess | Call `SLSNewWindow` with a NULL region from the probe and read the bounds back. |
| W-6 | P1 | Coordinates are truncated to integers on the wire, and `SLSMoveWindow` with a NULL point moves to (0, 0). | guess | Move a window to (100.5, 100.25) and read the bounds back; call `SLSMoveWindow` with NULL and record the error. |
| W-7 | P1 | `SLSSetWindowAlpha` is a stock stub. The server draws a window below alpha 1 only while it fades out a menu (M-3); an app cannot set alpha. No shadows. | mismatch: AppKit sets alpha on teardown, and TextEdit fades its first window in with alpha and `SLSSetWindowTransformAtPlacement` (also a stub) **[mac]** | Trace `SLSSetWindowAlpha` over the O-1 scenarios and a Dock hover; check whether shadows are server-drawn (the spike saw a separate `L008` shadow surface **[run]** in Apple's server). |
| W-8 | P2 | Window IDs start at **100**, are never reused, and each connection may own at most **64** windows (`WINDOW_LIMIT`). Connection IDs start at `0x10001`. | guess | Record window numbers and `SLSMainConnectionID` values for a freshly launched app; open more than 64 windows (TextEdit documents) and see whether anything stops. |
| W-9 | P1 | `SLSFindWindowAndOwner` ignores its two `u32` and one `u8` arguments and asks the server for the topmost window at a floored point. | binary for the prototype; Calculator passes (0, 1, 0) during a drag and gets other apps' windows back, Finder's desktop window included **[mac]** | Trace callers and their argument values (Dock drag and drop, `NSWindow windowNumberAtPoint:`), and test whether menus, status items and windows of other apps are skipped by some argument. |

## 3. Activation, front process and key focus

Our model: one active pid in the server, which changes only on a front-process request or a deferred click activation (#96 and #97, December 21), and gets the keyboard unless a window that prevents activation took it; the menu bar belongs to the last activated regular app. Key events carry no window, and the app decides which of its windows is key ([`input.rs`](../crates/windowserver-base/src/input.rs), [`sessions.rs`](../crates/windowserver-base/src/sessions.rs)). SkyLight builds the activation event itself and passes it to `-[NSApplication sendEvent:]` ([`appkit.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/appkit.rs)).

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| A-1 | P0 | Keys go to the active app with window 0 (`send_key` in [`input.rs`](../crates/windowserver-base/src/input.rs)); with no active app, to the owner of the front window, which a key press then activates. A release goes to the app that got the press. | guess | With the probe active, post a key while another app's window is frontmost-but-inactive: does the other app ever activate? Expected: no. Also post a key with no active app (after quitting it) and see which app gets it. |
| A-2 | P0 | Activation is an `NSEventTypeAppKitDefined` event (subtype 1 or 2) built in the app, with location 0, window 0 and `systemUptime` as timestamp, delivered with `sendEvent:` directly instead of through the event port. If there is no key window afterwards, SkyLight picks the first visible key-capable window that is not one of the app's `SLSSetMenuBars` image windows and calls `makeKeyWindow`. | run (the subtype); mismatch in part: activation arrives either as a type 20 event (flags `0x40`, no window) or as type 13 events at (0, 0), deactivation as type 19 **[mac]** | T-4 tap with all event types during activation by click, by Dock and by `activate-app`: record the AppKit-defined events' subtypes, data fields, window and timestamp. (Answered December 21: AppKit chooses the key window; see [Front process and click activation](internals/events-and-menus.md#front-process-and-click-activation-on-real-macos).) |
| A-6 | P1 | `SLPSGetFrontProcess` does not write the PSN on failure, `SLPSGetCurrentProcess` zeroes it; `SLPSSetFrontProcess` returns success when LaunchServices is not loaded. | guess | Low cost to check in the probe; only matters for error paths. |

## 4. Events and input routing

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| E-1 | P0 | **Event fields.** `locate` writes the event's window into field 51 for pointer, entered and exited events and into 91 and 92 for moves, presses, releases and drags only; key events get none of the three. Field 52 is the window owner on pointer events and the receiving connection on key events (#95, December 21); 40 is our pid on every event. We never set 39 (PSN), 41/43/44 (poster), 55 (`NSEvent` type) or 58. | fixed for 51, 52, 91 and 92 (#95); key events have no field 51; 91 and 92 differ from 51 during tracking **[mac]**. From T-4: every delivered event carries 39, 40 and the receiving app's own connection in 52 (key events too); 91 and 92 come only on moves, presses, releases and drags, not on keys, scroll or entered events; AppKit itself sets 51 on each key event to its key window. Also 59 is the flags, 169 the timestamp on server-made events, and AppKit reads 87, 110 and 166 (always 0) on nearly every event and 41 (poster pid) on key events **[mac]**; see [Event fields on delivery](internals/events-and-menus.md#event-fields-on-delivery) | An earlier host-driven trace saw 91 and 92 on key events, and posted keys have neither: recheck with T-5, together with 0, 4, 5, 7 and the hardware value of 41. |
| E-2 | P0 | No system-defined event before a mouse down or up. | mismatch: real macOS sends one before each host-driven press and release **[mac]**, and none for posted ones (T-4) **[mac]**, so it comes from the HID path | Record its subtype and data fields with T-5, then decide whether AppKit needs it (it may drive button state in `NSEvent pressedMouseButtons`). |
| E-3 | P0 | Background events: a mask without a shape covers the whole screen; a shape set while the pointer is inside sends entered at once; moves for a whole-screen region go to the app's topmost level-101 window; an app never gets a background copy for its own window ([`background.rs`](../crates/windowserver-base/src/background.rs)). | mismatch in part, guess in part (documented as "our choice") | Already seen: moves during tracking go to the open menu window **[mac]**. For tracking regions (#91), adding one under the pointer sends entered at once (22–33 ms, region ID in field 61) **[mac]**, which supports our choice for background shapes. Still to check: entered on a shape set under the pointer (Dock: set the shape while hovering), whether an app gets copies for its own windows, and what `0x400005f` and `0xffc01cfe` masks deliver. |
| E-4 | P0 | `SLSInputButtonState` and `SLSInputModifierKeyState` answer from the state WindowServer pushes; the modifier index mapping is ours. | binary and mac for the ABI; guess for indexes other than Command | Confirm modifier indexes 0–3 and 5–8 by holding each key during a traced press (only Command is confirmed). |
| E-5 | P0 | Pointer queries (`SLSCurrentInputPointerPosition`, `SLSGetCurrentCursorLocation`) make a synchronous IPC round trip each call and return (0, 0) on failure; real SkyLight reads shared memory. | binary | Count calls per second during a drag and during tracking with T-1. If they are frequent, the round trip matters for latency; the answer decides whether to add a shared-memory page. |
| E-6 | P1 | Double-click: **500 ms** and **4 points** on each axis, hard-coded ([`pointer.rs`](../crates/windowserver-base/src/pointer.rs)); one `event_number` counter for all buttons. | guess; posted clicks carry the click state their poster sets and no event number, so T-4 cannot answer | Read `defaults read -g com.apple.mouse.doubleClickThreshold`, then with T-5 click at 300, 500 and 700 ms and at 3, 5 and 8 points apart; record field 1. Check whether `event_number` is per button. |
| E-8 | P1 | Mouse events: pressure 1.0 when any button is down, stored as a double that the integer getter reads as 255 (#95, December 21). Click count 0 on motion; motion without a button counts as left. | fixed (#95): AppKit reads pressure with the integer getter, and Big Sur returns 255 on a press or drag and 0 on a release or move **[mac]**, as ours now does. Moves carry no click count **[mac]**, as ours do | With T-5, see whether hardware drags carry click count 1 (posted ones carry what the poster set) and what the button number is on a plain move. |
| E-9 | P1 | `SLEventPost` is a no-op; `SLEventCopyIOHIDEvent` and `SLEventGetEventRecord` return NULL. | guess | Trace whether any of the four apps calls them; if AppKit reads the record (layout known **[mac]**), implement it. |
| E-12 | P1 | IPC: unsent motion is coalesced, and a client with over 256 queued messages is disconnected. | guess; posted drags 30 ms apart were all delivered **[mac]**, too slow to show merging | With T-5, count moved events per second during a fast drag (several per frame), and while the app is busy. |

## 5. Keyboard

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| K-2 | P1 | Keyboard type hard-coded to **40**; autorepeat always 0; fn and numeric-pad flags on arrows and function keys hard-coded ([`keymap.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/keymap.rs)). | guess; posted key events carried keyboard type 46 from the default event source **[mac]**, which may not be what the VM's keyboard reports | With T-5: arrows, F-keys, a held key (autorepeat field 8), and `LMGetKbdType` in the probe. Record the VM's keyboard type, which may differ from a Mac's. |
| K-3 | P1 | Modifiers use a private bitmask in the protocol; Caps Lock toggles in the server and survives `ReleaseAll`; flags-changed events come from SkyLight. | run; posted flags-changed events carry only the poster's flags, with no device bits **[mac]** | With T-5, each modifier left and right: record flags-changed events and the device-dependent bits (`NX_DEVICEL*`). |
| K-4 | P1 | Unicode string capped at 32 UTF-16 units; a US fallback (shift XOR caps) when no layout is loaded; 23-entry XKB → TIS layout table ([`keyboard.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/keyboard.rs)). | guess | Compare the TIS input source IDs on the VM for each XKB name in the table (`defaults read com.apple.HIToolbox AppleEnabledInputSources` after adding each). |

## 6. Menu bar

HIToolbox tracks the bar itself, and WindowServer draws it from `SLSSetMenuBars` as window 3, fades closing menus and lays out status items. What real macOS does is in [Menu bar](internals/events-and-menus.md#menu-bar); the parts of `SLSSetMenuBars` we do not use yet (inactive image window, light and dark keys, tint, Big Sur's bar color) are in #69. Only the rows below are still open.

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| M-3 | P0 | `SLSSetWindowProperty` handles `FadeOnOrderOut` and `FadeDuration` only; every other key is dropped, and `FadeOnOrderIn` is not used. | mac for the fade keys; launches set `SpacesUnmovable`, `SetsCursorInBackground`, `kCGSWindowTitle` and `CaptureOnlyEventRegion` **[mac]** | Trace every key apps set with `SLSSetWindowProperty` across the O-1 scenarios, a Dock hover and a status menu, and whether any app fades a window in. |
| M-4 | P0 | While a menu is open, SkyLight republishes pop-up-level windows and the bar image window on every repaint and the app's other windows only every 250 ms ([`skylight/window.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/window.rs) `repaint_menu_windows`). | guess | Our own scheduling; check only that no app window that changes during tracking (a progress bar, a clock) visibly lags on macOS, so the 250 ms is a cost we chose rather than a difference anyone sees. |
| M-5 | P1 | Menu backdrop. Apps on Apple's SkyLight: the readback library fills in the menu panel's own color (0.9176 grey) behind the labels ([why](internals/skylight-windows.md#menus-drawn-in-software)). Apps on the pinned build of our SkyLight still get a fixed 0.925 grey rectangle inset 6 points. | mac for the holes and the layer they come from; the translucent material of a real menu is not drawn | Compare the color and corner radius with a menu on the VM's screen, and check a dark menu, whose labels use other blending. |

## 7. Status items

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| ST-1 | P1 | Server layout from the right edge by priority, index and preferred position, no spacing or margin, inside the bar owner's `menuBarStatusBarAvailableSpace`; items from the first that does not fit are hidden, and only owners on Apple's SkyLight are told (#69) (`layout_status` in [`operations/menu_bar.rs`](../crates/windowserver-base/src/operations/menu_bar.rs)). | mac for the available space, overflow and the recorded items; binary for the order ([facts](internals/events-and-menus.md#status-items-and-menu-extras)) | Answered on December 25 for ControlCenter's and SystemUIServer's items. Open: Spotlight and the input menu were not recorded, and an item without a preferred position is not given one. |
| ST-2 | P1 | Apps on Apple's SkyLight are told where their items are: notification 1310 or 1311 and an AppKit event of subtype 4 with the new frame. For the pinned build of ours, still used by ControlCenter, SkyLight calls `-[NSWindow setFrameOrigin:]` on the app's own window when the server sends `StatusFrame`. | mac for 1310 and the event, binary for 1311 ([facts](internals/events-and-menus.md#status-items-and-menu-extras)) | Answered on December 25 (scenario `status-items`). `StatusFrame` goes with the pinned build. |
| ST-3 | P1 | AppKit opens status item menus itself. `SLSCopySystemStatusBarMetrics` returns NULL, and a second click on an item sometimes leaves its menu open (#68). | guess | Trace `SLSCopySystemStatusBarMetrics` (return value) and what AppKit does between the press and the menu showing, and between a second press and the menu closing. |
| ST-4 | P1 | The server gives a window titled `com.apple.menuextra.*` the status level as soon as it is titled, before registration (`title_window` in `operations/windows.rs`, the `Title` request). | guess | Record the levels of menu extra windows and their panels before and after registration with T-3. |

## 8. Displays, Dock and scale

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| D-1 | P1 | **Display mode descriptions**: only the 0xd4 and 0x84 layouts are verified. Values at 0x04 (7), 0x1c (8), 0x20 (3), 0xb4 (1), the pixel encoding string, refresh and scale were filled by us ([`skylight/display.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/display.rs)). | binary for layout; guess for values | Call `SLSGetDisplayModeDescriptionOfLength` from the probe for every mode and hex-dump the records (std VGA and GPU boots). |
| D-2 | P1 | `SLDisplayCopyAllDisplayModes` returns an array holding **CFNumber 0** instead of `CGDisplayMode` objects, and the `SLDisplayModeGet*` accessors ignore their argument; one mode only; IOFlags `(1<<25)|7`. | mismatch: Calculator, TextEdit and Finder call it at launch and get mode objects (the one read: 640×480, IOFlags `0x0200040b`) **[mac]** | `CGDisplayCopyAllDisplayModes` in the probe: count, types, flags and sizes. Check which apps call it (System Preferences' Displays pane, goal 14). |
| D-3 | P1 | Display UUID `A4DA117B-2067-4430-8001-0000000000NN`, display ID 1. `SLSCopyActiveMenuBarDisplayIdentifier` and `SLSCopyManagedDisplaySpaces` return the same UUID; `SLSGetDisplaysWithUUID` maps that UUID back to the main display, anything else gives 0. | guess; mismatch: the menu bar and managed Spaces identifier is `FFFFFFFF-…`, and the display ID `0x5b81c5c0` on the VM **[mac]** (#92) | Record `CGMainDisplayID`, `SLSCopyDisplayUUID` and `CGDisplayCreateUUIDFromDisplayID` on the VM, and whether the `FFFFFFFF-…` value is the main display's UUID or a fixed "main display" identifier. Check whether anything compares the UUID to a fixed value. |
| D-4 | P1 | Dock rect from the opaque-pixel bounds of level-20 windows; orientation always 2 (bottom), reason 0, written in Apple's order (reason first). `SLSSetDockRectWithOrientation` is a stock stub. | Dock sends `(5, 2, rect)` at launch and other apps read back 5 in the first out-pointer (reason); the out-pointer order now matches **[mac]** | Store what Dock sends instead of deriving it from pixels. Still to trace: Dock at the left and right, magnification, autohide. |
| D-5 | P1 | `SLSServerMightHaveAcceleration` returns 0. | binary: returns a one-byte bool; mac: false on the `GPU=off` boot | Read it on both VM boots; record which code paths in AppKit or QuartzCore change on it. |
| D-6 | P1 | Backing scale is `max(requested resolution, display scale)`; scale 1 or 2 chosen from the host. | inferred ("WindowServer's backing contract") | On a 2× GPU boot, ask for resolution 1.0 on a window (`SLSSetWindowResolution`) and capture it: does the backing stay at 1×? |
| D-7 | P2 | Single display: `SLGetDisplaysWithRect` and `SLDisplayBounds` ignore their arguments; flips to bottom-left coordinates use the cached display height (0 before the first connection). | guess | Needs a second display; record only the single-display answers now. |
| D-8 | P2 | Power-state notifications are registered and never called back; `SLSDisplayManagerRequestDisplaysIdle` returns 0 (an archived note says real SkyLight returns 1004 without a display manager); headroom 1.0, depth 4, theme 0, underscan 0. | guess | Read each in the probe; cheap. |
| D-9 | P2 | `SLSCopyWindowColorSpace` returns the display's sRGB space for every window. | guess | Read it for an ordinary window and a menu bar image window. |

## 9. Rendering, flush and repaint

These are Sugarplum's own design (software readback of the layer tree), so there is no one-to-one macOS behavior; the checks look for what our scheduling assumes about apps.

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| R-1 | P1 | `schedule_repaint` runs `[NSApp updateWindows]`, a CoreAnimation flush and a repaint of every window 8 ms after a request; a run-loop observer at order 2,100,000 repaints surface windows with a 16 ms to 1 s backoff, because Dock never flushes after a commit. | mac for launch: Dock binds one surface per window to a layer context and never flushes, so the observer stands in for WindowServer compositing **[mac]** | Trace `SLSFlushWindow*`, `SLSReenableUpdateTokenWithSeed` and transaction commits for Dock, with and without S-1. If Dock relies on the server to composite its layers when hosting in WindowServer, our observer is the stand-in; document that instead of treating it as an app quirk. |
| R-2 | P1 | `SLSFlushWindowContentRegion` ignores its region; `SLSReenableUpdateTokenWithSeed` writes seed 1. | guess; callers pass NULL for the seed pointer **[mac]** | Trace the regions and seeds apps pass and the seed values real SkyLight returns. |
| R-3 | P1 | `SLSCreateLayerContext` returns a local counter ID and port 0, and refuses the capability probe (cid `0x21cef90`) so QuartzCore renders in the app. | binary; mac without S-1: the probe is the only call and returns the cid | With S-1 both ways, trace `SLSCreateLayerContext` returns on the VM to confirm the probe's meaning. |
| R-4 | P1 | `SLSBindSurface` supports only kind 4; surface opacity, resolution and properties are stored but ignored. | binary | Trace which kinds and properties appear on the VM (with S-1 both ways). |
| R-5 | P1 | Shadows are dropped from frames drawn while a window changes, then one full frame is drawn after it settles. Blank frames are never published. | run | Visual only. Capture the same window on both systems to compare shadow size and offset once shadows are server-side (W-7). |

## 10. Spaces

Spaces live in the server, but nothing on screen depends on them yet: switching Spaces hides nothing.

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| SP-1 | P2 | Space masks are ignored: every query returns every Space. | inferred (CGSInternal headers, Hammerspoon) | Create two desktops in Mission Control and call `SLSCopySpaces` and `SLSCopySpacesForWindows` with each mask bit alone. |
| SP-2 | P2 | `SLSSpaceCreate` always creates a system Space (type 2) and ignores its flag and options. | guess; Dock creates two Spaces at launch with flag 1 **[mac]** | Trace the arguments Dock passes when the user adds a desktop and when an app goes full screen. |
| SP-3 | P2 | `id64`, `ManagedSpaceID` and `wsid` are equal; the user Space is 1 with no UUID; created Spaces count from 2. | guess | The probe's `spaces` command already dumps the real dictionary; compare values. |
| SP-4 | P2 | Spaces never affect visibility. | gap | Record which windows `CGWindowListCopyWindowInfo` reports on screen after switching desktops, and which levels stay on every Space (menu bar, Dock, status items). |
| SP-5 | P2 | Single display for every managed-display call. | guess | Needs a second display. |

## 11. Cursor

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| C-1 | P2 | No cursor API: the DRM backend draws a fixed 12×19 arrow, winit none. | gap; the cursor is a WindowServer window in software rendering **[mac]** | For [goal 9](roadmap-backlog.md#9-mac-cursors): trace cursor calls (`SLSSetCursor*`, `SLSRegisterCursorWithData`, hide and show) during an I-beam hover, a resize and a busy app. Add them to T-1. |

## 12. Notification procs and other stock stubs

Real apps learn about activation, display, space and window changes through `SLSRegisterNotifyProc` and `SLSRegisterConnectionNotifyProc`. All of these fall to stock stubs, and our code pokes AppKit directly instead (activation, status windows, keyboard layout).

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| N-1 | P1 | `SLSRegisterNotifyProc`, `SLSRegisterConnectionNotifyProc`, `SLPSSetNotifications`, `SLPSModifyConnectionNotifications`, `_SLPSRegisterWithServer` are stock stubs. | gap; the types each app registers are listed in [SkyLight windows](internals/skylight-windows.md#which-skylight-functions-apps-call-at-launch) **[mac]** | Trace with `--backtrace` to name each handler, then DTrace which ones WindowServer sends during activation, a display change, a Space switch and a window close. This list is the best guide to which of our AppKit pokes can become notifications. |
| N-2 | P1 | `SLSAddTrackingRegion` returns 0, so AppKit skips every tracking and structural region call after it; real SkyLight returns a region ID **[mac]** (#91). `SLSNewConnection` returns connection 0, so Dock's desktop picture window lands on its main connection **[run]**. Also stock stubs, seen called: `SLSManagedDisplaysCopyRoleWindows`, `SLSAddTrackingRegion`, `SLSGetSymbolicHotKeyValue`, `SLSSetSymbolicHotKey`, `SLSGetGestureEventSubmask`, `SLSSetGestureEventSubmask`, `SLSSecondsSinceLastInputEvent`, `SLSSetConnectionProperty`, `SLSDisplayStatusQuery`, `SLSPackagesEnableConnectionOcclusionNotifications`, `SLSGetAppearanceThemeLegacy`, `SLSSetKitVersion`. Dock imports 184 `CGS*` functions, most still stubs. Zero stubs in our own overlay: `SLSCoordinatedLocalNotificationCenter`, `SLSCopyCoordinatedDistributedNotificationFencePort`, `SLSHWCaptureWindowListInRectWithSeed`, VBL and HDR queries, two Space spacer calls, two status bar transaction calls. | gap | T-1 then T-2: rank by call count and by whether the caller checks the result. Implement only those whose answers change behavior. |
| N-3 | P1 | `SLSessionCopyCurrentDictionary` returns a fixed dictionary (on console, login done under both `kCGSessionLoginDoneKey` and `kCGSSessionLoginDoneKey`, user ID, console set 0) with no session or audit ID or user name. | guess | Dump `CGSessionCopyCurrentDictionary` on the VM and match keys and types. |
| N-4 | P1 | `SLSServerPort` and `SLWindowServerCFMachPort` return a local receive port nobody services. | run | Trace what callers send on it, if anything. |
| N-5 | P1 | On first connection SkyLight sends the app its own open-application AppleEvent. | run (needed for `applicationDidFinishLaunching:`) | Trace where real apps get `aevt/oapp` (LaunchServices launch vs `open`); the fix belongs in the launch path (L-1), not in SkyLight. |

## 13. Launch arguments, environment and session

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| S-1 | P1 | Every app gets **`-NSWindowHostsLayersInWindowServer NO`** from the runners ([`sugarplum-vm-apps.sh`](../harness/tests/sugarplum-vm-apps.sh) and the others) and from the RunningBoard replacement ([`sugarplum-runningboardd.m`](../harness/shims/sugarplum-runningboardd.m)). | inferred | `ps -o args=` for Dock-launched and `open`-launched apps (no such argument expected); then T-2 Calculator with and without it. This also gates R-1 to R-4 and M-5. |
| S-2 | P1 | Every app gets `-ApplePersistenceIgnoreState YES`; Finder gets `-QuitMenuItem YES`. | run | Confirm real launches pass neither, and that Finder reads `QuitMenuItem` from its defaults (`defaults read com.apple.finder QuitMenuItem`). These are fine as session defaults but should move to preferences rather than arguments. |
| S-3 | P1 | Environment: `HOME`, `USER`, `LOGNAME` and `PATH` fixed to `alp`; the RunningBoard replacement lets its own base file override the caller's `__additionalEnvironment`. | guess | Dump the environment of a Dock-launched app (`ps eww`, `launchctl procinfo`) and record what LaunchServices puts in `__additionalEnvironment`. |
| S-4 | P1 | Dock and Finder are started directly by our session script with three shim libraries inserted; macOS starts them through `com.apple.Dock.agent` and loginwindow. | gap | `launchctl print gui/501/com.apple.Dock.agent` and the Finder and SystemUIServer jobs: arguments, environment and keep-alive policy, for [goal 10](roadmap-backlog.md#10-loginwindow-runs-the-session). |

## 14. RunningBoard and LaunchServices

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| L-1 | P1 | The RunningBoard replacement spawns apps itself with `posix_spawn` (stdin `/dev/null`); real RunningBoard creates launchd jobs. Handshake replies have empty key arrays; audit token words are faked (session 100000, pid version 1); assertions are stateless; monitors get only exit events (type 1 clean, 2 otherwise, domain 2 for signals); everything else gets error 501. | run (the whole [RunningBoard note](internals/runningboard.md)) | Insert a trace-only XPC interposer (adapt [`apple-lsd-shim.c`](../harness/shims/apple-lsd-shim.c)) into the real `runningboardd`: capture handshakes, a Dock launch request, state updates to monitors, and exit events for a quit, `kill -9` and a crash. `launchctl print gui/501` for the `application.*` jobs. |
| L-2 | P1 | The launchservicesd shim adds `LSWantsToComeForwardAtRegistrationTimeKey = true` to every foreground process that is not cacheable, and maps audit session 0 to 100000. | run; under Darling both apps take the `SLPSSetFrontProcess` + `SLPSPostShowReq` path at launch **[run]**, and on Big Sur apps launched by `open` or the Dock take the same path from `_RegisterApplication` **[mac]**; whether the key is what triggers it is still open; #96 depends on UI-element apps not getting it | `lsappinfo info` for a launched app: is the key present? Audit session IDs of GUI processes. |
| L-3 | P1 | Command numbers (500 = check-in is inferred), asynchronous replies and notification codes 512–517 in the [LaunchServices note](internals/launch-services.md) are from Darling runs. | run | `lsappinfo listen +all` during app switching, and the trace-only shim in the real `launchservicesd`. |
| L-4 | P1 | The database shim forces `FSNode canReadURL:` to YES for Calculator and TextEdit, and falls back to `rename()` when saving the store; `LS_DATABASE_DIR` and `lsd runAsRoot` are set by the runner. | run | `fs_usage` on `lsd` during `lsregister -f`; check the store name and whether `LS_DATABASE_DIR` is honored. |

## 15. Other shims and overlays

| ID | Pri | What we do | Known | Check on the VM |
| --- | --- | --- | --- | --- |
| X-1 | P1 | The startup metadata probe, inserted into every app, forces `_NSURLApplicationNapIsDisabledKey` = true and `_NSURLApplicationHighResolutionModeIsMagnifiedKey` = false ([`app_startup_metadata_probe.c`](../overlays/src/app_startup_metadata_probe.c)). | run | Read both keys for Calculator, TextEdit and Finder on the VM; if real answers differ (App Nap on by default), the workaround changes behavior beyond avoiding the lock cycle. |
| X-2 | P2 | The eligibility overlay returns 2 from `os_eligibility_get_domain_answer` without writing its output, 0 from `_os_feature_enabled_simple_impl` (every feature flag off), NULL from `__user_local_dirname` and `container_*` ([`libsystem_eligibility_compat.c`](../overlays/src/libsystem_eligibility_compat.c)). | guess | Call each in a probe on the VM; list the feature flags Big Sur's frameworks query (`/System/Library/FeatureFlags`) and whether any of them is on by default. |
| X-3 | P2 | Dock preferences plist: one Calculator tile with a bare path (`_CFURLStringType 0`), version 1; the shim keeps CoreFoundation in direct file access ([`sugarplum-vm-dock-setup.sh`](../harness/tests/sugarplum-vm-dock-setup.sh), [`apple-dock-prefs-shim.c`](../harness/shims/apple-dock-prefs-shim.c)). | run | `defaults read com.apple.dock` for a fresh user (expected `file://` URLs, type 15, `GUID`, `book`); whether Dock is sandboxed. |
| X-4 | P2 | IconServices shims: report sandbox success, `ENOATTR` for quarantine, and a fallback cache directory. | run | Which users run `iconservicesagent`, its cache directory and sandbox state. |
| X-5 | P2 | `SystemVersion.plist` overlay (`ProductCopyright 1983-2024`, `iOSSupportVersion 14.7`) and no `SystemVersionCompat.plist`. | guess | `cat` both files on the VM and copy the real values. |
| X-6 | P2 | Cache allowlists ([`config/cache-allowlists/`](../config/cache-allowlists/)) were selected by trial; the Finder prefix drops `com.apple.ProgressReporting` from FileCoordination. | run | Run each app with `DYLD_PRINT_LIBRARIES=1` on the VM and diff against allowlist plus Darling-provided images; `launchctl print system/com.apple.FileCoordination`. |

Darling-only workarounds (crash trace's nested `os_log` drop, `freadlink`, the dyld cache probe, the `mldr` patches) have nothing to compare on macOS, apart from the DSMOS check: dump a decrypted Finder `__TEXT` page in lldb on the VM and compare it byte for byte with `mldr`'s output.

## Already verified, no action

So nobody repeats them: the menu bar picture, owner rules and status item layout; `SLSSetMenuBars` contents and frequency; menu open, switch, close, fade and rapid-click timing; the fade properties and curve; bar presses as events for window 3 tagged with the owner's connection; event fields 39, 40, 51, 52, 91 and 92 during tracking; the system-defined event before each mouse down and up (its fields are E-2); the legacy event record layout; window levels from `SLWindowLevelForKey`; transaction opcodes for level and order; `SLSInputButtonState`, `SLSInputModifierKeyState` and `SLSSetWindowProperty` ABIs. See [Events and menus](internals/events-and-menus.md) and [SkyLight windows](internals/skylight-windows.md).

## Suggested order

1. Done December 20: the launch traces were read for O-*, N-*, R-*, D-4 and the stock stubs, and all four apps were traced under Darling. Fixed after it: `SLSGetPotentiallyActiveDisplayList`, `SLDisplayIsOnline` and `SLSGetDisplaysWithUUID` (Dock now creates and orders its desktop picture window, which draws nothing yet), the Dock rect out-pointers (D-4) and `SLSServerMightHaveAcceleration`'s width. Filed instead of fixed: tracking regions (#91, N-2) and the `FFFFFFFF-…` managed display identifier (#92, D-3).
1a. Done December 20: `scenario.sh --trace paired` repeats the paired steps on Big Sur (`logs/vm/bigsur/scenarios-2026-12-20/paired-6/`, with diffs against the Darling paired traces). One difference remains: closing the edited document shows a save sheet on Big Sur and none under Darling. Findings went to A-3, A-4 and L-2.
1b. Done December 20: the T-4 recordings were read against sections 4 and 5. Closed: E-7 (the scroll fields AppKit reads, for #28), E-10 (AppKit read no field above 169; the conversion mismatch is now E-8) and E-11 (event timestamps are `mach_absolute_time` nanoseconds, which our timestamps match). Mismatches found and filed: key character fields (K-1, #94), pressure (E-8, #95), field 52 on key events (ours is 0; Big Sur's is the app's own connection) and 91/92 on entered events (we set them; Big Sur does not) (E-1, #95). Host-driven input is #93. Most of what is left needs hardware events (T-5).
1c. Done December 21: A-3, A-4 and A-5 on Big Sur with DTrace on WindowServer (`scenario.sh --ws-dtrace --trace-launched activation-launch activation-clicks close-key`, `logs/vm/bigsur/activation-20261221/`). A-5 matches our server. Mismatches filed: activation follows front-process requests, not the first window (#96); click activation is deferred, honours activation tags and can give the keyboard to a non-front app (#97). Facts in [Front process and click activation](internals/events-and-menus.md#front-process-and-click-activation-on-real-macos).
1d. Done December 21: O-1 to O-5 from a reset VM (`reset.sh`) with the probe's raw SkyLight windows (`ordering-raw`) and traced TextEdit and Finder (`ordering-textedit`, `ordering-finder`), DTrace on WindowServer (`ws-ordering.d`) and on TextEdit (`client-transactions.d`); `logs/vm/bigsur/scenarios-20261221/`. Transactions apply at the commit, AppKit orders by window group (all group calls are stubs for us), a window stays hidden until ordered in, and `SLSOrderFrontConditionally` depends on the front process. Filed: #99 (transactions, groups, modes) and #100 (visibility and conditional ordering, blocked by #99).
1e. Done December 21: K-1 closed. The key character fields (#94) and the pressure, field 52 and 91/92 mismatches (#95) were fixed, and DTrace on TextEdit's `UCKeyTranslate` ([`key-translate.d`](../harness/macos-probe/key-translate.d), scenarios `dead-key` and `layout-key`, `logs/vm/bigsur/scenarios-20261221/k1*`) showed that the app translates keys and composes dead keys itself ([Event fields on delivery](internals/events-and-menus.md#event-fields-on-delivery)).
2. The remaining P0 checks in sections 3 and 4: ordering, activation and event fields are what the open menu issues (#62, #67, #68) and every later app depend on.
3. S-1, because it decides how to read every surface and flush trace.
4. P1 checks by subsystem, each closing with an internals note update and an issue for any mismatch worth fixing. For a row on the overlay side ([rows by side](#rows-by-side-for-goals-27-and-28)), name the server handler of goal 27 that has to answer it: the overlay is a pinned build and gets no fixes.
5. P2 when the goal that needs them starts.
