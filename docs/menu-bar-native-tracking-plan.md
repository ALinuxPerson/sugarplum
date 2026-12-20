# Plan: let HIToolbox track the menu bar

Status: approved December 16, 2026. Steps 1 to 4, 6 and 7 done on December 20 (see each step's status); step 5 not started. Revised December 20 after tracing real macOS; the changes to steps 1, 5 and 6 await the owner's review. Tracks #60 (and #62). Delete this file when the last step lands; lasting facts go to [events and menus](internals/events-and-menus.md).

## Goal

Menu bar events reach the app unchanged and HIToolbox's own tracking opens, switches and closes menus. SkyLight stops deciding menu behaviour. WindowServer supplies the state HIToolbox asks for and owns the menu bar on screen, as Apple's does. The evidence is in [HIToolbox's own menu bar tracking](internals/events-and-menus.md#hitoolboxs-own-menu-bar-tracking) (Darling, `logs/vm/native-menus-20261216/`) and [Menu bar tracking on real macOS](internals/events-and-menus.md#menu-bar-tracking-on-real-macos) (the Big Sur reference VM, `logs/vm/bigsur/menu-native-20261220/`).

## What real macOS showed

Traced on the Big Sur reference VM with DTrace and lldb on December 20. Details and sources are in the internals note.

- The bar on screen is WindowServer's own window (number 3, level 24, full width). The app draws its titles into an off-screen image window and names it in `SLSSetMenuBars`, together with the highlighted title's rectangle and a tint color. WindowServer draws the image and, we infer, the highlight. Our server instead shows HIToolbox's `Menubar` window as an ordinary window found by its title.
- `SLSSetMenuBars` is sent on every highlight change, not once.
- During tracking, moves anywhere go to the app as events for its open menu window; presses over another app's window go to the tracking app as events for that window, tagged with the owner's connection, and to the owner as usual. Presses, drags and the release on the bar go to the bar window.
- Menus open on the press, about 5 ms later when warm. Closing on an item takes about 347 ms (a 104 ms item blink, then a 236 ms fade that WindowServer runs from two window properties); a click outside about 250 ms; Escape about 5 ms. Real macOS honours every rapid click and falls about 1.2 s behind at 100 ms per click.
- `SLSInputButtonState(1, button)` returns an 8-bit bool; HIToolbox reads buttons 0–31 on each press.
- The app draws the highlighted title in white into the image window itself; WindowServer only adds the pill behind it. The app's four other bar windows are light- and dark-text copies, sent only for a translucent bar, which software rendering never has.

## Rules for every step

- Roles as in [AGENTS.md](../AGENTS.md): the orchestrator specs and runs the VM, one reused Sonnet coder writes the code.
- Each step is one commit on its own, `Refs #60`, and leaves `menus`, `menu-perf` and `paired` no worse than before it. Steps 1–3 add what native tracking needs while the interception still runs. Step 4 switches over and deletes the old path in the same change.
- Before implementing any SkyLight symbol, read its Big Sur `20G1443` disassembly for argument and return widths. Signatures marked *verify* are not yet checked.
- When a question is about what macOS does, answer it on the Big Sur reference VM first: the probe and SkyLight call tracer being built in `harness/macos-probe/` can trace the same app on real macOS and on Darling for comparison.
- After Rust changes: `just check`, and `just build-windowserver --check` when a compositor crate changed. After an overlay rebuild: the `otool` and `nm` checks, and every new symbol in [`exports.txt`](../crates/skylight-ffi/exports.txt).
- Deploy matching SkyLight and WindowServer builds together. Record thermals and the stock dyld mtime with each VM result.

## Step 1: a background mask without a shape covers the screen

HIToolbox sets `SLSSetBackgroundEventMask(cid, 0x24000fe)` with no shape about 15 ms after the press that starts tracking, and sets it to 0 when tracking ends. On real macOS the app then gets events from the whole screen.

- [`background.rs`](../crates/windowserver-base/src/background.rs): give `Shape` a region that is either the whole screen or a list of rectangles. A mask set with `keep_shape` for a `cid` that never had a shape gets the whole screen. A later `SLSSetBackgroundEventMaskAndShape` replaces it with rectangles as today. A zero mask still removes the entry.
- Route as real macOS does while the mask is on:
  - A press, release or other button event over another app's window goes to the tracking app as an event for that window, tagged with that window's owner connection, and to the owner as usual. If the event message cannot carry the owner connection, add it to the protocol.
  - Mouse moves anywhere go to the tracking app as events for its open menu window, with coordinates relative to that window. Before tracking, moves go to the active app's main window, as today.
  - A release goes to the window that got the press.
  - An app still never gets one event twice: nothing extra is sent when the window under the pointer is its own.
- Replace the old "window 0" rule. Real macOS tagged a desktop press with Finder's desktop window; window 0 remains only for points no window covers.
- The fields to fill, as real macOS does: field 51 the window number and 52 its owner connection, except for the bar window, where 52 is the receiving app's own connection; 39 and 40 always the receiving app; the window-relative location (what `SLEventGetWindowLocation` returns) relative to the window in 51, which for moves during tracking is the open menu window. If the protocol carries only the screen location, add the window-relative one or what is needed to derive it.
- HIToolbox calls `SLSOrderFrontConditionally(menu, 0)` on every press while tracking; keep that cheap and never treat it as an open.
- Tests in `windowserver-base`: with a shapeless mask, a press over the desktop and over another app's window reaches the tracking client tagged with that window and owner and still reaches the owner; moves reach the client for its menu window; over its own window nothing extra is sent; clearing the mask stops them; the Dock's shape tests are unchanged.
- VM: `paired` and `dock` once each (the Dock is the other user of background events).

## Step 2: button and modifier state from WindowServer

`SLSInputButtonState` and `SLSInputModifierKeyState` return 0 from stock stubs during tracking. HIToolbox's `GetCurrentButtonState` calls `SLSInputButtonState(1, n)` for buttons 0–31 on every press, and the app calls `SLSInputModifierKeyState(0, n)` for keys 0–5 and 7.

- Both return an 8-bit bool (verified in the binary); the button state is 1 for a pressed button and 0 unless the first argument is 1. Implement them in [`events.rs`](../crates/skylight-ffi/src/events.rs) next to `SLEventSourceButtonState`, answered from the `PointerState` request. If its reply has no modifiers, add them to the reply in [`sugarplum-protocol`](../crates/protocol/src/reply.rs); do not cache them in SkyLight.
- Tests: a two-client WindowServer test that both clients read the same buttons and modifiers; an FFI test under Rosetta for the return widths.
- VM: `paired` once (shared runtime).

## Step 2b: window levels and ordering set in transactions

Added December 20 while preparing step 3. In a DRM `menus` run no window was ever given level 101: AppKit and HIToolbox set a menu window's level with `SLSTransactionSetWindowLevel`, which falls through to a stock stub, as do `SLSTransactionOrderWindow`, `SLSTransactionOrderWindowGroup`, `SLSTransactionResetWindow`, `SLSTransactionCommit` and `SLSSetWindowLevelsForActivation` (Finder, Calculator and TextEdit all call them; `logs/vm/debian13-vm/native-menus-step2-20261220/`). Step 1's menu window and step 3's signal both need the server to know the level.

- Done now: `SLSTransactionSetWindowLevel` forwards the level (the registry's `popup_level` stays untouched until step 3) and `SLSTransactionCommit` returns 0. DRM `paired` and `menus` pass and menu windows reach the server at level 101.
- Moved to step 4, because the interception cannot live with them (DRM `menu-perf`: Escape stops closing a menu):
  - `SLSTransactionOrderWindow`, with the server applying the release focus rule on order-out, pop-up level windows no longer taking the keyboard, and key events going to the active app with no window. Written and unit-tested on `wip/native-menu-orders-focus-keys`; `paired`, `menus` and `layout-de` passed with it.
  - Step 2's `SLSInputButtonState` and `SLSInputModifierKeyState` exports (restore them from `c6d0183`). With the real button state HIToolbox waits for the release the interception drops.
- So steps 1–3 can only add server-side plumbing. Whatever makes HIToolbox see true state lands with the switch in step 4.
- `menu-perf`'s bar sweep is unreliable on the interception itself: the build before step 1 passed 1 of 3 runs on December 20 (one title over 1.1 s, or 4 of 5 opened). Do not read a sweep failure before step 4 as a regression without a baseline run.
- `SLSSetWindowLevelsForActivation` (AppKit passes 101 and 101 for menus), `SLSTransactionOrderWindowGroup` and `SLSTransactionResetWindow` stay stock stubs; see the internals note.

## Step 3: know a menu is open from window levels

Do this in the same change as step 4 (decided December 20, see step 2b): it changes what the interception reads, and the interception's own tests are not a reliable guard.

Today "a menu is open" means "SkyLight called `pop_up`". Native tracking never sets that, which is why highlights went unpainted for 3 s and backdrops were missing. On real macOS an open menu is the app's window at level 101; status items are at 25, the Dock at 20 and Notification Center at 23, and nothing else was at 101.

- [`window.rs`](../crates/skylight/src/window.rs): record in the registry whether each window is ordered in. `menu_tracking()` becomes "this process has an ordered-in window at `WindowLevel::PopUpMenu`". Remove `MENUS_TRACKING` and the `Tracking` guard.
- Backdrop ([`bitmap.rs`](../crates/skylight/src/bitmap.rs) caller): draw it for `popup_level` windows as well as status pop-ups.
- `repaint_menu_windows`: a menu window is one at pop-up level, the menu bar or a status pop-up. Remove the "under a quarter of the screen" test.
- Check on the Darling VM that nothing else sits at level 101 for long (tooltips, the Dock's labels). If something does, say so and stop: the signal then needs to come from the server.
- VM: `menus` and `menu-perf` (still on the old path, must still pass), `controlcenter` once for status pop-ups.

## Step 4: switch to native tracking and delete the interception

- [`runtime.rs`](../crates/skylight/src/runtime.rs): remove the three menu bar blocks in `handle_message`, `open_menu_at`, `open_menu`, `outside_click`, `outside_click_event`, `release_dropped`, `INPUT_SERIAL`, `HOVER_SWITCH_DELAY` and their tests.
- [`appkit.rs`](../crates/skylight/src/appkit.rs): remove `Titles`, `TITLES`, `PressAction`, `MENU_CLICKS`, `MENU_PRESSED`, `Dismissal`, `DISMISSING`, `track_menu`, `menu_window_shown` and their tests. Keep `popup` and `status_menu` for status items.
- [`window.rs`](../crates/skylight/src/window.rs): remove `MENU_TOP_LIMIT` and the call in `order_window`.
- `sugarplum-sys`: remove `MenuObject::title_bounds`, `submenus`, `Application::main_menu` and `hitoolbox::menu_title_bounds` if nothing else uses them.
- Highlight: on real macOS the app's bar image does not appear to carry the title highlight; WindowServer draws it from `SLSSetMenuBars`. Check on Darling whether HIToolbox still paints the highlight into its `Menubar` window once interception is gone. If it does not, move step 5's highlight drawing before this step.
- Harness: [`sugarplum-vm-menu-perf.py`](../harness/tests/sugarplum-vm-menu-perf.py) reads `opening menu from the menu bar` lines that will no longer exist; make it work from the compositor log alone. Add the #62 case to `menus`: press on a title, drag to an item, release, check the result.
- Acceptance on DRM, all in one build:
  - `menus` passes, including Finder View → as List, which failed in the experiment. If it still fails after steps 1–2, find out why before going on; do not put interception back.
  - `menu-perf`: bar sweep, single opens and hover gap within their current budgets. For reference, real macOS in software rendering: open about 5 ms warm (45 ms when the menu's window is created), bar sweep switch 6–16 ms.
  - Closing takes about 347 ms from release on an item and about 250 ms for a click outside on real macOS too, almost all of it HIToolbox's own blink and fade timers, so do not count it as a Darling cost.
  - `paired` and `finder-browse` pass.
  - Rapid clicks are measured and reported, and judged in step 6.
- Rewrite "Clicking and sweeping the bar while a menu is open" in the internals note to describe what is true afterwards.

### Step 4 status (December 20)

Done together with step 3 and the rest of step 2b. Evidence in `logs/vm/debian13-vm/native-menus-step4-20261220/` (DRM, nominal to fair thermals, stock dyld mtime unchanged).

- Accepted on one build: `menus` six runs in a row (Calculator and Finder View items, press, drag and release on an item for #62, TextEdit Undo, the three-app focus sequence), `paired`, `finder-browse`, and `menu-perf` twice (bar sweep p90 385 and 427 ms, single opens p90 248 and 68 ms, hover gaps p90 244 and 192 ms).
- Found on the way, all recorded in the internals notes:
  - The state calls must not make a round trip: HIToolbox polls them and a first open took 10 s. WindowServer pushes button and modifier state and SkyLight answers from its copy.
  - `SLSOrderFrontConditionally` must always send its order, because AppKit raises a clicked window with it.
  - Moves over the tracking app's own windows are for the open menu window too.
  - Nothing republished a layer-hosted window after a menu closed, so Finder's View items looked as if they did nothing in about two runs of three. SkyLight now reads the windows again four times in the 1.5 s after a menu closes. A window an app changes with no input at any other time is still not republished until the next input, flush or activation: that gap is older than this plan and needs its own issue.
- Left for step 6: 30 clicks 100 ms apart showed 32 menus, the last 4.0 s after the last click.
- Not done: event field 39 (the receiving app's process serial number), whose encoding is not verified on macOS.

## Step 5: WindowServer owns the menu bar

Replaces "register the menu bar instead of matching its title". On real macOS the app never shows its bar window; it describes the bar to WindowServer, which draws it in a window of its own.

- SkyLight: implement `SLSSetMenuBars(cid, CFArrayRef bars, CFDictionaryRef attributes)` (*verify* the return width) and `SLSCopyActiveMenuBarDisplayIdentifier(cid)` (*verify*: returns the display's UUID string; HIToolbox calls it three times before each `SLSSetMenuBars`). Forward, per display: `menuBarImageWindow`, `menuBarInactiveImageWindow`, `menuBarDisplayID`, `menuBarFlags`, `menuBarStatusBarAvailableSpace`, `kSLMenuBarIsRevealedKey` and the `menuBarMenuTitlesArray` rectangles (CFData of four doubles, menu bar points, empty when no menu is open); and from `attributes`: `menuBarTitleMaterialTintColor`, `kSLSMenuBarReduceTransparency`, `kSLSMenuBarIncreasedContrast` and `menuBarRTL`.
- Protocol: a `MenuBars` client message with those fields. WindowServer stores them per connection; nothing in SkyLight decides from them.
- WindowServer: own the bar as a server window at the menu bar level, full width, 24 points. Draw a pill in the tint color at the highlight rectangle, then the active app's `menuBarImageWindow` over it; the image already carries the highlighted title in white. Real macOS in software rendering sends Reduce Transparency and draws an opaque bar, so an opaque bar matches. Status items stay their own processes' windows at level 25 above it.
- The image windows are never on screen: the server must not composite them as ordinary windows. Check on Darling whether HIToolbox orders them in at all once `SLSSetMenuBars` exists.
- Owner, as real macOS does it (see [Menu bar owner and status item layout](internals/events-and-menus.md#menu-bar-owner-and-status-item-layout-on-real-macos)):
  - Store one bar record per connection from every `MenuBars` message, whoever sends it. A message never changes the owner.
  - The server sets the owner itself when the front app changes to a regular app (activation, hiding or quitting the front app). UI-element and background processes never become the owner; the bar stays with the last regular app.
  - Redraw when the owner sends `MenuBars` and when the owner changes, drawing the new owner's stored record at once. If it has none yet (launch), keep the previous bar until its first message; never blank the bar.
- Status items: the server lays them out. Give them the rightmost `min(menuBarStatusBarAvailableSpace, bar width)` points, place them from the right, order out every item from the first that does not fit and tell its owner, and leave visible items in place. Recompute on owner changes, the owner's `MenuBars` and status window changes. The app shortens its own titles; the server never does.
- Input: a press on the bar goes to the owner as an event for the server's bar window, tagged with the owner's connection, in screen coordinates; drags and the release follow the press.
- Remove the three `"Menubar"` string comparisons and the compositor's 24-point strip, which the server-owned bar replaces. Update the server tests that create a menu bar by title.
- Leave out for now and note in the issue: `menuBarInactiveImageWindow` (probably for displays without the active menu bar; we have one display) and the `kSLMenuBarImageWindowLight`/`Dark` and inactive light/dark keys, which HIToolbox sends only for a translucent bar. WindowServer falls back to the image window when they are absent, and so should ours.
- This step may need splitting into forwarding plus drawing, then input plus removing the title matching. Decide when it starts.
- VM: `menus`, `paired` and `controlcenter`.

## Step 6: rapid clicks

Native tracking carried out 30 clicks 100 ms apart one by one and finished 4.6 s late. The old code met the 500 ms budget by discarding clicks. Real macOS (see the internals note) drops nothing either: at about 96 ms per click its last menu came 1.1–1.3 s after the last press, and at 150 ms or more it kept up. So our backlog is about 3.5 times the Mac's, and the gap is our cost per open and close, not a missing discard rule.

1. Measure one open and one close in the app on Darling with the perf setup from `logs/vm/debian13-vm/perf-20261215/`, and compare with the Mac: open about 5 ms warm, close on an item about 347 ms, a click outside about 250 ms. Software readback of the menu on open is the first candidate.
2. Close fade in WindowServer: store the window properties `FadeOnOrderOut` (bool) and `FadeDuration` (float seconds) from `SLSSetWindowProperty`; on an order-out with the flag set, keep the window on screen, ease its alpha to 0 along the cosine curve over the duration, then order it out; a later order-out or any order-in ends the fade at once and an order-in shows the window at full alpha. Support `SLSOrderWindowList` with one and two entries. This is only visual: HIToolbox waits its own 236 ms timer either way, so ordering out at once is also correct in timing.
3. Re-measure. Proposed budget for the owner to decide: at 100 ms per click, all 30 clicks honoured in order and the last menu within about 1.5 s of the last press; at 150 ms or more, no backlog.
4. Fix the `menu-perf` rapid expectation, which does not match the Mac: with an even number of title clicks the Mac ends with no menu open (the clicks pair up into open and close), so `--expect-last-title Help` is wrong for that case.
5. Do not add a rule that drops presses: the Mac never drops them.

### Step 6 status (December 20)

Evidence in `logs/vm/debian13-vm/native-menus-step6-20261220/` (DRM, nominal thermals).

- Measured from the compositor log: a switch on hover shows the next menu 33 to 70 ms after the move; a close takes about 300 ms, 240 of them HIToolbox's own fade timer; our share is under 10 ms per transition (two flushes of the bar, no readback of the menu). A first open creates the window and takes about 100 ms (440 ms for Finder's View).
- The backlog was ours in one place: the repaints after a menu closes were scheduled for every switch and ran back to back when the burst ended. Only the last close's passes run now. 30 clicks about 150 ms apart: the last menu came 2.3 and 2.6 s after the last click, down from 3.7 to 4.0 s; every click is honoured and none dropped.
- The close fade is in WindowServer (`FadeOnOrderOut`, `FadeDuration` through `SLSSetWindowProperty`). The log shows fades of 236 ms starting and ending; no screenshot of a half-faded menu was taken.
- `menu-perf` fails the rapid phase when the last menu shows more than 3.0 s after the last click (`RAPID_BACKLOG_BUDGET_S`). The target is 1.5 s once the open and close costs are optimized (real macOS is about 1.2 s); what is left is mostly the six first opens in the burst and the fade timer real macOS also pays.
- Not done: applying the two entries of `SLSOrderWindowList` in one server step.

## Step 7: status items (separate issue)

Retry AppKit's own `popUpStatusItemMenu:` with native tracking in place. It "entered HIToolbox without displaying a menu" before, and `SLSCopySystemStatusBarMetrics` is still a stub. If it works, remove the swizzle and the `popup` and `STATUS_TRACKING` flags. Open an issue for this when step 4 lands; it does not block #60.

### Step 7 status (December 20)

Done (#66). AppKit's own `popUpStatusItemMenu:` opens status item menus through HIToolbox's tracking; the swizzle, SkyLight's `popup` path and the status pop-up flag in the protocol are removed. DRM `systemuiserver` (Eject and Time Machine: the menus now open directly under the bar with the item highlighted, so two expected images changed), `menus` and `paired` passed; evidence in `logs/vm/debian13-vm/native-menus-step7-20261220/`. `SLSCopySystemStatusBarMetrics` was not needed and stays a stub. Open: keys go to the active app, so Escape does not close a status menu; real macOS gives the tracking process key focus (`SLPSStealKeyFocusReturningID`).

## Wrap-up

- Update [HANDOFF.md](../HANDOFF.md), the #60 description and its **Done** test, and close #62 only on the owner's word.
- Delete this file.
