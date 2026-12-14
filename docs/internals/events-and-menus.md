# Events, activation and menus

Build: Big Sur `20G1443`, Intel `x86_64`.

## Input

- HIToolbox asks for a Mach port with `SLSGetEventPort`, wraps it in a `CFMachPort`, and on each wake calls `SLEventCreateNextEvent` until it returns NULL. A header-only Mach message is enough to wake it. **[binary]** **[run]**
- HIToolbox and AppKit read events only through `SLEvent*` accessors. AppKit takes the window number from field 51. **[binary]**
- An event is a CF type. **[binary]**
- WindowServer, not the app, translates keycodes with the keyboard layout and tracks dead-key state (we use `UCKeyTranslate` with the current TIS source's `uchr` data). **[inferred]** **[run]**
- A control's mouse-down runs a nested event loop inside `nextEventMatchingMask:`, so drag and release must arrive through the same run loop. **[run]**

## Activation

- WindowServer tells an app it is active with an `NSEventTypeAppKitDefined` (13) event, subtype 1 activated or 2 deactivated. **[run]**
- `activateIgnoringOtherApps:` and `deactivate` alone left `NSApp.active` unchanged. **[run]**
- AppKit checks the LaunchServices menu bar owner while activating, so report the front app first. See [LaunchServices](launch-services.md). **[run]**

## Menu bar

- Each app draws its own menu bar in windows titled `Menubar`, and registers them with `SLSSetMenuBars`. The server shows the active app's. **[run]**
- HIToolbox `_GetMenuTitleBounds` gives each title's rectangle in top-left global coordinates. `NSMenu` itself wants bottom-left screen points. **[binary]** **[run]**
- Big Sur backs `NSMenu` with `NSCarbonMenuImpl`, reached through `_menuImpl` and `_principalMenuRef`. **[binary]**

## Status items and menu extras

- SystemUIServer loads the extras named in its `menuExtras` argument. **[run]**
- When `CGSMenuBarExists` is false, loading can be delayed 20 seconds. **[run]**
- A status window draws its first frame before `SLSTransactionSystemStatusBarRegisterSortedWindow`. Until then, don't let it activate its process. **[run]**
- Status windows are at level 25. **[run]**
- A click goes to `-[NSStatusItem popUpStatusItemMenu:]`. Its native popup needs status bar metrics a replacement server must supply. **[run]** **[inferred]**
