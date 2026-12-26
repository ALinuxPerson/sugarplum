# App startup

Build: Big Sur `20G1443`, Intel `x86_64`.

## Registration

`NSApplicationMain` → `+[NSApplication sharedApplication]` → HIToolbox menu bar setup → `GetCurrentProcess` → HIServices `_RegisterApplication`. It happens before any window exists, and aborts the process if either check fails: **[run]** **[binary]**

- `SystemVersion.plist` must report a major version from 10 to 15. Darling reports 26.4, and its server restores that file at boot.
- `launchservicesd` must hand back an application ASN.

## Launch events

- `applicationDidFinishLaunching:` did not run after `finishLaunching` for an app started from a shell. Sending the app its own `aevt/oapp` AppleEvent ran it. **[run]**
- On Big Sur the first `aevt/oapp` event is sent by the launching side: LaunchServices has a routine for it (`hintAppleEventsAndSendInitialAppleEvent`). **[binary]** An app we start directly gets none. On Apple's SkyLight, Calculator and TextEdit start without it: TextEdit opened its untitled document in the runs with and without the event. **[run]**
- For an open event, AppKit first restores the app's saved windows and opens an untitled document only from the completion of that step. **[binary]** With a `com.apple.TextEdit.savedState` left by an earlier run, TextEdit started, drew its menu bar and never made a document window; with the folder moved away it made one every time (5 of 5 runs, against 0 of 2). **[run]**
- Calculator builds its keypad there, by loading the `BasicAndSci.calcview` plug-in with `NSBundle`. Without that it has no keys. **[run]**
- It first draws a 326×215 frame with only the display, then the 232×321 keypad. This can take many seconds, so the first flush is not readiness. **[run]**

## Services that fail quietly

- `NSBundle` plug-in loading returns Cocoa error 3584 with Darling's `libquarantine`. Big Sur's works. **[run]**
- AppKit asks `IOSurface` for maximum width, height and row bytes during startup (QuartzCore `init_max_renderable_iosurface`), and can block there. See [IOSurface](iosurface-and-iokit.md). **[run]**
- A lock cycle can hang startup: the main thread holds a URL's resource-cache lock and wants the LaunchServices database lock (Finder magnification, via `NSScreen`), while the Safari recommendation worker holds the database lock and wants the URL lock. **[run]**
- Answering two private URL keys without LaunchServices avoids it: `_NSURLApplicationNapIsDisabledKey` and `_NSURLApplicationHighResolutionModeIsMagnifiedKey`. See the [probe](../../overlays/src/app_startup_metadata_probe.c). **[run]**

## Launch arguments

- `-NSWindowHostsLayersInWindowServer NO` keeps Core Animation layers rendering in the app, which a client-side renderer needs. **[inferred]**
- `-ApplePersistenceIgnoreState YES` stops saved windows from reopening. Without it, a relaunched Finder restored an old window order. **[run]**
- Finder has no Quit item unless started with `-QuitMenuItem YES`. **[run]**

## Sandbox and preferences

- When `cfprefsd` access is refused, CoreFoundation switches the process to reading preference files directly. It asks `sandbox_check` first. **[run]**
- HIToolbox takes the app's keyboard layout from the `com.apple.HIToolbox` preferences. Before it reads them it asks `sandbox_check` for `user-preference-read` on that domain. If that is refused, it goes through an XPC service instead. **[binary]** When CoreFoundation then reads the file in the process, it asks the same question again with `sandbox_check_by_audit_token`. Darling refuses both, and every app then has the US layout, whatever the file says. With only the first one allowed that did not change; with both, TextEdit used the German layout of the file. **[run]**
- Darling refuses `user-preference-read` for every other domain an app asks about too, the app's own included (`com.apple.TextEdit`, `kCFPreferencesAnyApplication`). What apps miss because of that has not been checked. **[run]**
- The layout is the only enabled input source, or else the first of `AppleInputSourceHistory`. An entry for a keyboard layout must have exactly three keys: `InputSourceKind`, `KeyboardLayout ID` (a number) and `KeyboardLayout Name`. **[binary]** The numbers and names are in the index of `AppleKeyboardLayouts-L.dat`: 178 records of 64 bytes from offset 0x20, each with the offset of the name at 4 and the number at 8. German is 3, U.S. is 0. **[binary]**
- Clients check `sandbox_check(getpid(), "mach-lookup", …, "com.apple.runningboard")` before connecting, and give up without logging much if it fails. **[run]**
