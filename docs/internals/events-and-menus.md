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

## Status items and menu extras

- SystemUIServer loads the extras named in its `menuExtras` argument. **[run]**
- When `CGSMenuBarExists` is false, loading can be delayed 20 seconds. **[run]**
- A status window draws its first frame before `SLSTransactionSystemStatusBarRegisterSortedWindow`. Until then, don't let it activate its process. **[run]**
- Status windows are at level 25. **[run]**
- ControlCenter owns the Wi-Fi, Control Center (`BentoBox`) and Clock items in Big Sur. Each is an `NSStatusItem` window titled `Item-N` and then renamed to the item's name. **[run]**
- ControlCenter opens both panels in windows titled `Control Center`. Moving the status windows only in the compositor left both panels off screen. Calling `-[NSWindow setFrameOrigin:]` on each status window from the main loop, using bottom-left screen coordinates, moved the panel anchors to the visible items. On the 800-point display, a 24-point item at Cocoa y=776 put the panel top at Quartz y=24. **[run]**
- A click goes to `-[NSStatusItem popUpStatusItemMenu:]`. Its native popup needs status bar metrics a replacement server must supply. **[run]** **[inferred]**
