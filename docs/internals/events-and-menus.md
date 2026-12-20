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

- Each app draws its own menu bar in windows titled `Menubar`, and registers them with `SLSSetMenuBars`. The server shows the active app's. **[run]**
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

## Status items and menu extras

- SystemUIServer loads the extras named in its `menuExtras` argument. **[run]**
- When `CGSMenuBarExists` is false, loading can be delayed 20 seconds. **[run]**
- A status window draws its first frame before `SLSTransactionSystemStatusBarRegisterSortedWindow`. Until then, don't let it activate its process. **[run]**
- Status windows are at level 25. **[run]**
- ControlCenter owns the Wi-Fi, Control Center (`BentoBox`) and Clock items in Big Sur. Each is an `NSStatusItem` window titled `Item-N` and then renamed to the item's name. **[run]**
- ControlCenter opens both panels in windows titled `Control Center`. Moving the status windows only in the compositor left both panels off screen. Calling `-[NSWindow setFrameOrigin:]` on each status window from the main loop, using bottom-left screen coordinates, moved the panel anchors to the visible items. On the 800-point display, a 24-point item at Cocoa y=776 put the panel top at Quartz y=24. **[run]**
- A click goes to `-[NSStatusItem popUpStatusItemMenu:]`. Its native popup needs status bar metrics a replacement server must supply. **[run]** **[inferred]**
