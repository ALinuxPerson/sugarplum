# Events, activation and menus

Build: Big Sur `20G1443`, Intel `x86_64`.

## Input

- HIToolbox asks for a Mach port with `SLSGetEventPort`, wraps it in a `CFMachPort`, and on each wake calls `SLEventCreateNextEvent` until it returns NULL. A header-only Mach message is enough to wake it. **[binary]** **[run]**
- HIToolbox and AppKit read events only through `SLEvent*` accessors. AppKit takes the window number from field 51. **[binary]**
- An event is a CF type. **[binary]**
- Big Sur `SLEventGetFlags` zero-extends the event's 32-bit flags field, and `SLEventSetFlags` writes the low 32 bits. The public CoreGraphics `CGEventFlags` type is 64 bits. The left/right modifier masks are named in IOKit's `IOLLEvent.h`. **[binary]** [Big Sur IOKit header](https://github.com/phracker/MacOSX-SDKs/blob/master/MacOSX11.3.sdk/System/Library/Frameworks/IOKit.framework/Versions/A/Headers/hidsystem/IOLLEvent.h#L230-L238)
- WindowServer, not the app, translates keycodes with the keyboard layout and tracks dead-key state (we use `UCKeyTranslate` with the current TIS source's `uchr` data). **[inferred]** **[run]**
- With the native event bridge, Big Sur TextEdit accepts uppercase input after Caps Lock was enabled in another app. SkyLight produces the translated text and sets the Caps Lock flag on each event from the state sent by the compositor. **[run]**
- A control's mouse-down runs a nested event loop inside `nextEventMatchingMask:`, so drag and release must arrive through the same run loop. **[run]**
- `SLSGetCurrentCursorLocation` writes a pair of doubles through its second argument and returns zero. `SLSCurrentInputPointerPosition` returns the same pair by value. Both read the same shared cursor location and fall back to the default point when it is unavailable. **[binary]**
- `SLEventSourceButtonState` takes a source and a button index, checks the shared state for indexes 0 through 31, and returns a Boolean. **[binary]**
- In the pinned Darling VM, a `mach_absolute_time` sample converted to nanoseconds fell between Linux `CLOCK_MONOTONIC` samples taken just before and after it. Linux `CLOCK_MONOTONIC_RAW` was about 558 ms ahead. WindowServer uses `CLOCK_MONOTONIC` for event timestamps so they can be compared with events created in SkyLight. **[run]**

### Background event mask and shape

Big Sur `20G1443`. An app can ask WindowServer for pointer and button events while the pointer is over a region, whichever window is there. The Dock uses it for hot corners and to learn that the pointer reached its shape.

- `SLSSetBackgroundEventMaskAndShape(int32 cid, uint32 mask, CGSRegionRef shape)` returns 0. The shape may be NULL. Call sites pass masks such as `0x302` (left mouse down, entered, exited), `0x300`, `0x400005f`, runtime values, and 0 to clear. **[binary]**
- `SLSSetBackgroundEventMask(int32 cid, uint32 mask)` changes only the mask, for example to `0xffc01cfe` or 0, and keeps the shape. `SLSGetBackgroundEventMask(int32 cid, uint32 *mask)` writes the mask through a 4-byte out pointer. **[binary]**
- Mask bit n is `CGEventType` n: 1 and 2 left down and up, 3 and 4 right, 5 moved, 6 and 7 left and right dragged, 8 entered, 9 exited, 25 and 26 other down and up, 27 other dragged. **[binary]**
- Region coordinates are global screen points from the top left, like the regions of `SLSNewWindow`. `CGSRegionEnumerator`, `CGSNextRect` (NULL at the end) and `CGSReleaseRegionEnumerator` list the rectangles. **[binary]**

Sugarplum keeps the shapes in WindowServer, per connection and `cid`. Each pointer move updates whether the pointer is inside any rectangle. A crossing sends entered or exited if the mask has the bit. While the pointer is inside, a move, drag or button event the mask has is also sent when the window under the pointer is not the app's own, so the app never gets one event twice. These events carry window 0 unless the app owns the window under the pointer. A shape set while the pointer is inside it counts as a crossing and sends entered at once. This is our choice, not something seen on macOS. **[inferred]**

The mask and shape each live only in WindowServer, and SkyLight keeps no copy. `BackgroundEvents` sets both, or with its keep-shape flag only the mask (`SLSSetBackgroundEventMask`), and `BackgroundMask` asks for the mask back (`SLSGetBackgroundEventMask`). In the Debian 13 VM the Dock only called the shape form, hundreds of times during a hover sweep, and Calculator read the mask at startup. A compositor that does not know `BackgroundMask` never answers, so that read waits for SkyLight's request timeout. **[run]**

## Activation

- WindowServer tells an app it is active with an `NSEventTypeAppKitDefined` (13) event, subtype 1 activated or 2 deactivated. **[run]**
- `activateIgnoringOtherApps:` and `deactivate` alone left `NSApp.active` unchanged. **[run]**
- AppKit checks the LaunchServices menu bar owner while activating, so report the front app first. See [LaunchServices](launch-services.md). **[run]**
- A UI-element (`LSUIElement`) or background-only app must not be activated because it launched. ControlCenter flushes each status window before giving it level 25, so a server that activates an app on its first ordinary-looking frame hands ControlCenter the menu bar. Our server learns the policy from SkyLight before the first window. **[run]**

## Menu bar

- Each app draws its own menu bar in windows titled `Menubar`. Our SkyLight leaves `SLSSetMenuBars` to the stock stub, so the server shows the active app's `Menubar` window as an ordinary window. **[run]** On real macOS that window stays off screen and WindowServer shows its contents in a menu bar window of its own: see [Menu bar tracking on real macOS](#menu-bar-tracking-on-real-macos). **[mac]**
- On Big Sur `20G1443`, HIToolbox's `WindowData::ResetCGContext` resets the transform on the context from `SLWindowContextCreate`, then translates and flips it in points. This discards scaling applied with `CGContextScaleCTM`. **[binary]**
- Setting `kCGContextDeviceScale` on the [bitmap delegate](../../crates/sys/src/coregraphics.rs) keeps the device scale through that reset. At 2×, Calculator's menu labels and Apple logo then occupy rows 6–37 of the 48-pixel bar. With only the drawing transform scaled, they occupied rows 27–43. **[run]**
- HIToolbox `_GetMenuTitleBounds` gives each title's rectangle in top-left global coordinates. `NSMenu` itself wants bottom-left screen points. **[binary]** **[run]**
- Big Sur backs `NSMenu` with `NSCarbonMenuImpl`, reached through `_menuImpl` and `_principalMenuRef`. **[binary]**

### Clicking and sweeping the bar while a menu is open

Big Sur `20G1443` HIToolbox, with the menu bar windows our server draws. **[run]**

- A menu opened with `-[NSMenu popUpMenuPositioningItem:atLocation:inView:]` runs its own tracking loop on the main thread. A block queued for the default run loop mode does not run until it ends, so a press on another title queued behind it opens that menu only after the first closes. Rapid clicking then replayed every click in turn, seconds late.
- `-[NSMenu cancelTracking]` did not end that loop. A press that belongs to no window (window 0) does, as a click on the desktop would, and the loop takes about 300 ms to return. Send it once per open menu: each further one is another event the app must work through.
- A press or release passed to the menu bar window makes HIToolbox open and close a menu of its own, which kept Finder busy for seconds during a burst of clicks. Our server opens the title's menu itself and drops the release over the bar. A release over the menu is still passed on, even though the server sends it to the menu bar window that took the press, so press, drag and release on an item chooses it. SkyLight tells the two apart by the pointer's position.
- Moving the pointer into another title with a menu open opens that title's menu, with or without a button down, after a 40 ms wait so that a pointer which jumps to a title and presses at once counts as the press. Switching takes about 350 ms in the VM, most of it closing the open menu.
- While a menu is open, the app's large windows are republished only every 250 ms, so a menu highlight keeps its frame rate. HIToolbox switches menus inside its own tracking loop, so SkyLight takes the open title from the position of the pop-up window ordered in last.
- Menus are windows AppKit keeps and orders in again, so after the first open nothing is created. Pop-up windows opened by HIToolbox on its own carry no title or flag from our side, so menu repaints pick windows by size.

### HIToolbox's own menu bar tracking

Big Sur `20G1443` Finder and Calculator, with a SkyLight build that passed every menu bar event to the app unchanged. **[run]**

- A press delivered to the `Menubar` window reaches HIToolbox's menu bar tracking, which opens the title's menu, switches menus as the pointer moves along the bar, and closes on a second press. Calculator's View → Scientific and View → Basic worked by separate title and item clicks.
- When tracking starts HIToolbox calls `SLSSetBackgroundEventMask(cid, 0x24000fe)` with no shape (buttons, moves, drags, scroll wheel and other-button down), and sets the mask back to 0 when it ends. It expects these events from the whole screen. Our server keeps an empty shape for a mask set without one, so it sends none.
- During tracking the app also calls `SLSInputButtonState`, `SLSInputModifierKeyState`, `SLSCopyActiveMenuBarDisplayIdentifier`, `SLSSetWindowAlpha` and `SLSSetMenuBars`, all of which fall through to stock stubs. A menu is ordered out twice about 240 ms apart when it closes.
- A bar sweep opened each title 183–393 ms after the pointer reached it, and single opens took 96–281 ms. Thirty clicks 100 ms apart were each carried out in turn, the last menu showing 4.6 s after the last click.

### Menu bar tracking on real macOS

Big Sur `20G1443` Calculator on the Big Sur reference VM, traced with DTrace and lldb while the pointer was driven from the host. The menu bar facts held both with Apple's paravirtualized GPU and in software rendering at 1280×800; the timings below are from the GPU boot. **[mac]**

- The menu bar on screen is window 3, owned by WindowServer at level 24 and as wide as the display. The app has no menu bar window of its own on screen. Status items are windows of their own processes at level 25, and an open menu is a window of the app at level 101. The Dock's window is at level 20. In software rendering the cursor is a WindowServer window too.
- `SLSSetMenuBars(cid, bars, attributes)` tells WindowServer what to show in window 3. `bars` is a mutable array with one dictionary per display: `menuBarImageWindow` and `menuBarInactiveImageWindow` (two of the app's own windows), `menuBarDisplayID`, `menuBarFlags` (2), `menuBarStatusBarAvailableSpace` (758 points at 1280 wide), `kSLMenuBarIsRevealedKey` (1), `kSLMenuBarRevealDurationKey` (0) and `menuBarMenuTitlesArray`. `attributes` holds `menuBarRTL`, `kSLSMenuBarReduceTransparency`, `kSLSMenuBarIncreasedContrast`, `kSLSMenuBarHasHiddenUserspaceBarKey` and `menuBarTitleMaterialTintColor`, a `CGColor` (the accent blue, 0, 0.44, 0.96).
- `menuBarMenuTitlesArray` holds one 32-byte `CGRect` of doubles for the highlighted title, in menu bar points, and is empty when no menu is open: File (130, 0, 50, 24), Edit (172, 0, 52, 24) and View (216, 0, 58, 24) in Calculator.
- The app draws the highlighted title itself, in opaque white, into `menuBarImageWindow`; the other titles stay black at alpha 217. On each highlight change `HIMenuBarView::DrawSelf` redraws only that window, flushes it and calls `SLSSetMenuBars`. WindowServer adds only the pill behind the title, from the rectangle and the tint. In the window 3 capture the pill was gray (192, 192, 192) in software rendering. **[mac]** On the server, `set_menu_bars` → `rebuild_one_menu_bar` copies the chosen bar window's backing into an IOSurface named "Menubar text" that becomes the contents of sublayers of window 3, and `resize_one_pill` sizes the pill layers, drawn with CoreUI's menu bar material and the tint. **[binary]** **[mac]** for the calls
- The active image window is at level 24, full width and 24 points high, the inactive one at level 0, both never on screen and with a different backing store type from ordinary windows. Window 3 captured on its own showed Calculator's titles. In software rendering its background was opaque gray, and `kSLSMenuBarReduceTransparency` was 1, though the user had not set Reduce Transparency.
- At launch HIToolbox creates the bar window that becomes `menuBarImageWindow` (through `CreatePlatformWindow`), then `HIMenuBarView::DrawSelf` creates five more full-width windows, one per `DrawIntoWindow(window, bounds, scale, bounds, flag, HIMenuBarTextAppearance, context)` variant: (flag, appearance) = (0, 0), (1, 1), (1, 2), (0, 1) and (0, 2). The (0, 0) window is `menuBarInactiveImageWindow`. The four others were never named in `SLSSetMenuBars`, in light or dark mode, nor with `IsMenuBarTransparencyEnabled` forced to return true. `DrawIntoWindow` runs again on a Dark Mode change, not on a title highlight.
- Captured with the probe: (1, 1) holds every title in white at alpha 230, (1, 2) every title in black at alpha 217, (0, 1) faint white and (0, 0) and (0, 2) faint black at alpha 64. Flag 1 is active text and flag 0 inactive; appearance 1 is light text and 2 dark text. The variants do not follow the highlight and are only drawn at launch and on appearance changes. No `SLS` call links them to the image window. **[mac]**
- The four are sent as `kSLMenuBarImageWindowLight` (1, 1), `kSLMenuBarImageWindowDark` (1, 2), `kSLMenuBarInactiveImageWindowLight` (0, 1) and `kSLMenuBarInactiveImageWindowDark` (0, 2) in each bar dictionary, but only when `IsMenuBarUsingSystemAppearance` is false. That needs both `IsMenuBarTransparencyEnabled` and `_HIWindowUseBackdrops` (new look and Reduce Transparency off). **[binary]** Software rendering does not meet it, so the VM sent none of them; forcing only `IsMenuBarTransparencyEnabled` was not enough. **[mac]**
- WindowServer's `window_for_drawing_menu_bar` picks the window to show: for the active bar the light variant if `menu_has_dark_background`, else the dark one, falling back to the image window when the id is 0; for a bar that is not active, the inactive light or dark variant, then the inactive image, then the image. **[binary]** On the VM its record held only the image and inactive image, and it returned the image window. **[mac]** The inactive set is probably for a bar on a display without the active menu bar (HIToolbox also has `IsMenuBarViewOnActiveDisplay` and `MBWindows::SecondaryMenuBarVisChanged`). **[inferred]** Neither the translucent nor the inactive path is tested: the VM has one display, and its GPU boot crash-looped WindowServer twice.
- Dark Mode changes only `menuBarTitleMaterialTintColor` (0, 0.48, 1 instead of 0, 0.44, 0.96); the windows stay the same.
- At launch the image window gets an event mask, no shadow, tags and properties, level 24 (also for activation), opacity off, a title and release-backing-on-order-out, and is never ordered in. Each variant only gets created, shaped, given a resolution and drawn. **[mac]**
- HIToolbox also calls `SLSSetMenuBars` when the app is activated (`HIApplication::HandleActivated` → `SetMenuBarObscured` → `MenuBarInstance::Show`). `SLSCopyActiveMenuBarDisplayIdentifier` returned `FFFFFFFF-FFFF-FFFF-FFFF-FFFFFFFFFFFF` on the one-display VM. **[mac]**
- A closed menu window kept a near-zero alpha (0.04) while off screen, so the close fades the menu without `SLSSetWindowAlpha`. **[inferred]** that the second order-out ends that fade.
- A press on the bar reaches the active app as a mouse-down for window 3, tagged with the app's own connection, in screen coordinates. Drags and the release after it go to window 3 as well, even over an open menu.
- HIToolbox opens the menu on the press, not the release. `SetupMenuTracking` sets the background mask to `0x24000fe` about 15 ms after the press, and the menu is ordered in 20–70 ms after it (`SLSOrderFrontConditionally`, then a transaction commit). The first open of each menu also creates its window. Menu windows are kept after that.
- While a menu is open, mouse moves anywhere on screen reach the app as events for the open menu window, with coordinates relative to it. A press over another app's window reaches it as an event for that window, tagged with the other app's connection. That press also goes to the other app, which became active when the desktop was clicked.
- Before tracking, mouse moves go to the active app's main window even when the pointer is over the bar.
- When an item is chosen, the menu is ordered out about 110 ms after the release, ordered out again about 240 ms later, and only then does `TearDownMenuTracking` set the background mask back to 0. Closing by a click outside also orders out twice. Escape orders out once. Neither close calls `SLSSetWindowAlpha`. About 20 s after the last menu closed, HIToolbox called it once on every cached menu window.
- `SLSSetMenuBars` is called from `MenuBarInstance::SetServerBounds` whenever the bar is flushed, so about once per title highlight. Three calls to `SLSCopyActiveMenuBarDisplayIdentifier` precede each one. It is not a one-time registration: it sends the current highlight each time.
- On a press, HIToolbox's `GetCurrentButtonState` calls `SLSInputButtonState(1, n)` for buttons 0–31; it was 1 for button 0 while pressed. It calls `SLSInputModifierKeyState(0, n)` for keys 0–5 and 7, all 0 with no modifiers held. **[mac]** Both return an 8-bit bool (`setne al`, upper bits of `rax` left as they were). `SLSInputButtonState` returns 0 unless the first argument is 1; for `SLSInputModifierKeyState` 0 selects the HID lock state and `0x80000000` the scoreboard. **[binary]**
- In the legacy event record SkyLight decodes, the type is a 32-bit value at offset 0x08, the screen location two doubles at 0x10, the window location at 0x20, the timestamp at 0x30, the flags at 0x38, the window number at 0x3c and the owning connection at 0x40. A system-defined event comes before each mouse-down and mouse-up.
- Through the public `CGEvent` getters, events from `SLEventCreateNextEvent` carry the target process serial number in field 39, the target pid in 40, the window number in 51 and a connection that looks like the window owner's in 52; 55 is the `NSEvent` type and 58 repeats the timestamp. **[mac]** (from one Calculator run, not yet rechecked)
- `__interpose` entries in a library inserted with `DYLD_INSERT_LIBRARIES` also catch calls between images inside the dyld shared cache, such as HIToolbox calling SkyLight; a library loaded later with `dlopen` does not. Calculator accepts the insertion with SIP and AMFI off, but it is sandboxed and can only write inside its container. **[mac]**

## Status items and menu extras

- SystemUIServer loads the extras named in its `menuExtras` argument. **[run]**
- When `CGSMenuBarExists` is false, loading can be delayed 20 seconds. **[run]**
- A status window draws its first frame before `SLSTransactionSystemStatusBarRegisterSortedWindow`. Until then, don't let it activate its process. **[run]**
- Status windows are at level 25. **[run]**
- ControlCenter owns the Wi-Fi, Control Center (`BentoBox`) and Clock items in Big Sur. Each is an `NSStatusItem` window titled `Item-N` and then renamed to the item's name. **[run]**
- ControlCenter opens both panels in windows titled `Control Center`. Moving the status windows only in the compositor left both panels off screen. Calling `-[NSWindow setFrameOrigin:]` on each status window from the main loop, using bottom-left screen coordinates, moved the panel anchors to the visible items. On the 800-point display, a 24-point item at Cocoa y=776 put the panel top at Quartz y=24. **[run]**
- A click goes to `-[NSStatusItem popUpStatusItemMenu:]`. Its native popup needs status bar metrics a replacement server must supply. **[run]** **[inferred]**
