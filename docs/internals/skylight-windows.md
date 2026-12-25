# SkyLight windows and surfaces

Build: Big Sur `20G1443`, Intel `x86_64`. Our own SkyLight is a pinned build and its source is no longer in the repository: signatures and cache addresses are next to each export in [`crates/skylight-ffi/` at `1dfc727`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight-ffi/src/lib.rs).

## Framework loading

- Apple's SkyLight links CoreGraphics and QuartzCore. CoreGraphics links back to SkyLight with `LC_LOAD_UPWARD_DYLIB`. **[binary]**
- The overlay (our own SkyLight) links a Rust static archive with Clang. Using `objc2-app-kit` for `NSApplication` and `NSWindow` methods and `objc2-quartz-core` for `CALayer` and `CATransaction` left no AppKit or QuartzCore dependency in the final Mach-O. Class lookup still happens at runtime. Check the overlay with `otool -L` since Cargo test binaries link separately. **[binary]**
- Generated `NSEvent` constructors and menu methods also leave the overlay free of an AppKit load command. The observer imports `CFRunLoopGetMain`, `CFRunLoopObserverCreateWithHandler` and `CFRunLoopAddObserver` from the existing CoreFoundation dependency. **[binary]**
- Adding `-framework CoreGraphics` supplied the bitmap, drawing and color space imports, including `kCGColorSpaceSRGB`. The private `CGSGetRegionBounds` still uses runtime lookup. **[binary]**
- With all three binding crates, the DRM [paired run](../archive/checkpoints.md#generated-framework-bindings) rendered both apps, resized TextEdit and returned focus to Calculator for `2 + 3 = 5`. **[run]**
- Dock installed the generated run-loop observer in the [SystemUIServer control](../archive/checkpoints.md#appkit-events-and-run-loop-observers). Both status menus opened and dismissed with the generated popup method. **[run]**

## Shape of the API

- CoreGraphics' `CGS*` names re-export `SLS*` functions in SkyLight. **[binary]**
- Many `SLS*` setters only send a request and return nothing. Callers that expect a status ignore it. **[binary]**
- Return and out-parameter widths matter: some booleans are one byte, errors are 32-bit (0, 1000 failure, 1001 illegal argument). **[binary]**
- `SLSTransactionCreate` returns an owned CF object that AppKit releases after commit. Returning NULL crashes in `CFRelease`. **[run]**

## Windows

- AppKit creates windows from a region, often at 1×1, then sets the real shape. **[run]**
- The macOS 11.3 SDK assigns public backing-store values 0 to retained, 1 to nonretained, and 2 to buffered. Big Sur `20G1443` SkyLight takes a 32-bit backing argument in `SLSNewWindow`, and its creation path also has distinct cases for 5 and 6. The public SDK leaves those cases unnamed. **[binary]** [macOS 11.3 SDK CGWindow.h](https://github.com/phracker/MacOSX-SDKs/blob/master/MacOSX11.3.sdk/System/Library/Frameworks/CoreGraphics.framework/Versions/A/Headers/CGWindow.h#L22-L27)
- The macOS 11.3 SDK declares `CGWindowLevel` as a signed 32-bit integer. `CGWindowLevelKey` is a separate enum whose members resolve to levels through `CGWindowLevelForKey`. [macOS 11.3 SDK CGWindowLevel.h](https://github.com/phracker/MacOSX-SDKs/blob/master/MacOSX11.3.sdk/System/Library/Frameworks/CoreGraphics.framework/Versions/A/Headers/CGWindowLevel.h#L18-L48)
- In Big Sur `20G1443`, CoreGraphics re-exports this lookup from SkyLight as `SLWindowLevelForKey`. Its table agrees with the SDK's named numeric levels. The Dock key 7 maps to level 20, and Floating and Torn-Off Menu both map to 3. **[binary]**
- Backing contexts are 8-bit premultiplied ARGB, little-endian (`CGBitmapInfo` `0x2002`). **[run]**
- A window's layer tree arrives as `SLSSetWindowLayerContext(cid, wid, CAContext *)`, an Objective-C object. `renderInContext:` on its layer draws it in software, with [holes in menus](#menus-drawn-in-software). **[run]**
- `SLWindowServerCFMachPort` must return a port with a send right. **[run]**

- Queries about a window of this process (`SLSGetWindowBounds`, `SLSGetWindowSize`, `SLSGetWindowLevel`, `SLSGetWindowResolution`, `SLSGetWindowTags`, `SLSWindowIsOrderedIn` and the other metadata getters) are answered from the last `Geometry` and `Metadata` replies WindowServer gave for that window; only the first query after a change is a round trip. Finder made 220 bounds queries in 30 rapid menu clicks, each waiting for the server's frame. **[run]** The cache is dropped for a window whenever SkyLight sends a message that can change the answer (create, shape, move, order, title, level, status item, opacity, resolution, tags, release), after the message is written so a reply already in flight is not kept, and when WindowServer pushes a `StatusFrame`. Flushes and fade properties do not drop it: neither is part of either reply, and the server changes a window's geometry or metadata only for those messages and for status item layout (its `StatusFrame`), as read in our server's code. Windows the process does not own are asked every time. Offline-tested only. **[inferred]**

## Transforms, alpha and snapping in the server

- A window keeps one transform per *placement*, a number the client picks, and the server combines them. **[binary]** TextEdit used placement `0x8000000` for its opening animation and `0x8000001` for a slide. **[mac]**
- The transform on the wire is the inverse one, in the window's own points: it maps a point of the picture to a point of the window. The opening animation starts at scale 1000 with a translation that keeps the window's centre in place, so the picture starts at a thousandth of its size. **[mac]**
- Setting an alpha carries a duration. Zero ends a running fade and applies the alpha at once; anything else fades from the current alpha. **[binary]**
- An obscured cursor (while typing) comes back when the pointer reaches a different position, not on any event. **[binary]**
- When a live resize starts, AppKit asks the server for the rectangles to snap to. The server offers windows from level 0 up to the asking window's own level, leaving out windows of the same movement group and nearly transparent ones, whole if nothing covers them and in part otherwise, then the Dock. **[binary]** The one recorded answer was Calculator's frame and the Dock's. **[mac]**
- A window has one movement parent, and the nesting stops at five levels. The movement group a window reports is its direct children. **[binary]**
- Ordering groups are one flat list, front to back, stored with every member. Adding a window puts it directly in place in that list; ordering relative to a member that is in no group starts a new one. **[binary]**

## Layer contexts and surfaces

- QuartzCore creates a `CAContext` by calling `SLSCreateLayerContext`, and drops the context on any non-zero result. **[binary]**
- It also probes that function with cid `0x21cef90` and NULL pointers. Real SkyLight answers with the cid, which selects the remote render server. Returning an error keeps rendering in the app. **[binary]** **[run]**
- A surface is added to a window, given window-relative top-left bounds (a `CGRect` passed on the stack), bound to a context ID (kind 4; kind 1 names a window) and ordered. **[binary]**
- `SLSOrderSurface` place: 1 above, -1 below, 0 out. **[binary]**
- The [readback library](../../crates/layer-readback/src/bitmap.rs) draws a surface's layers with their origin at the window's and cuts them off at the surface's bounds, as our own SkyLight did. This has only been seen with surfaces that cover the whole window, as all of Dock's do **[run]**, where it makes no difference whose origin it is. What Big Sur does with a smaller surface is not known: check it before relying on one.
- `SLSAddSurface` writes 0 to its out-pointer and returns nonzero on failure. `SLSSetSurfaceBounds` sends `CGRectIntegral` of the bounds. `SLSBindSurface(cid, wid, sid, int kind, int flags, uint32_t id)` returns 1000 for a window the client does not know. **[binary]**
- `SLSGetWindowResolution` asks WindowServer the first time and then answers from the client's record of the window. **[binary]**

## Rendering cost of layer trees

Software readback with `-[CALayer renderInContext:]` on `20G1443` under Darling. Times are from the Debian VM at 2560x1600 pixels.

- A layer with a shadow or filter is drawn inside a CoreGraphics transparency layer. The shadow is a Gaussian blur that runs on the CPU in vImage convolution, spread over dispatch worker threads. **[run]**
- The transparency layer is as large as the context's clip, not the layer. Dock's tree covers about 280x150 points, but its window is the whole screen, so one `shadowRadius` of 20 blurred the full window: 264 ms per frame, 58% of all samples in convolution. Clipping the context to the union of the visible layers' frames, grown by about three shadow radii, cut a frame to 33 ms with the same pixels. **[run]**
- The blur costs about kernel width times area and does not change between frames while the shadow's layer does not. Dock's floor layer is its only shadowed layer. Leaving shadows out of frames drawn while the window is changing, then drawing one full frame once it settles, brought a frame to 11 ms. **[run]**
- Layer shadow opacity can be set to zero and restored around a render inside a `CATransaction` with actions disabled. The render has to run on the thread that owns the layers. **[inferred]**
- Comparing a frame without shadows with the last one shown never settles if that one has shadows: the two take turns. The readback library compares it with the last frame without shadows instead. **[inferred]**
- Dock does not flush its windows after a CoreAnimation commit, so a run-loop observer repaints surface windows. A 100 ms minimum interval between passes capped Dock at 10 frames a second before render time counted. **[run]**

## Menus drawn in software

What `renderInContext:` does to a light Big Sur menu, and why the readback library fills a color in afterwards ([`underlay`](../../crates/sys/src/quartzcore.rs)).

- With no render server, the menu's material is an ordinary opaque layer the size of the window, 0.9176 grey. Its root layer clips to a corner radius of 6 points. **[run]**
- The enabled items' labels are in one layer over it whose `compositingFilter` is the string `plusD` (plus darker). Disabled items and key equivalents are in a second layer without a filter. **[run]** **[mac]**
- Drawing the whole tree with `renderInContext:` replaces the panel under the enabled labels with nearly transparent pixels (alpha 1 of 255). An `NSMenu` drawn the same way on a real Big Sur `20G1443` has them too, so this is Apple's code and not Darling: 9,323 of 43,472 pixels for three items. **[mac]**
- Measured there and no help: filling the bitmap before drawing, `multiplyBlendMode` or `darkenBlendMode` instead of `plusD`. Without a filter the whole panel is lost. The label layer alone, over a filled bitmap, draws correctly, and so does a small tree made by hand. Which step of QuartzCore's drawing goes wrong is not known. **[mac]**
- Filling the panel's color in behind the finished drawing closes the holes. The labels are then blended normally, a little lighter than plus darker makes them. **[run]**

## When window contents are read back and published

This is what the pinned build of our own SkyLight does. For apps on Apple's SkyLight, see the [readback library](../../crates/layer-readback/src/lib.rs).

SkyLight reads a window's layers with software readback and sends the frame to WindowServer only when something asks. A layer change by itself triggers nothing: there is no hook on a CoreAnimation commit. **[run]**

- AppKit's `SLSFlushWindowContentRegion` and `SLSFlushWindow` publish the window named (always). AppKit calls them for the menu bar window but not for the browser windows of Finder, which host layers: the trace shows no flush call for those after a view change. **[run]**
- `schedule_repaint` reads every window with a layer context or surface, on the main queue, at most one pass pending. It runs on input events that are not plain motion, on app activation, on `SLSReenableUpdateTokenWithSeed` and on surface changes. While a menu is open, only the pop-up level windows and the menu bar are read and published each time, and the others at most every 250 ms.
- The run-loop observer (after CoreAnimation's commit observer) repaints only windows with surfaces, as the Dock needs. Its interval starts at 16 ms, doubles while passes find nothing new up to 1 s, and returns to 16 ms on a change or an input event.
- A menu that closes by ordering out its pop-up level window starts four further passes, at 250, 600, 1000 and 1500 ms, which publish only changed frames, because the command it chose runs after the close with no input to follow. A change in any other window with no input and no flush call stays unpublished until one of the triggers above. **[inferred]**

## Display

- `SLSGetDockRectWithOrientation` asks WindowServer for the Dock rectangle. In Big Sur `20G1443`, the reply carries four single-precision coordinates, which SkyLight widens to the caller's `CGRect`. The orientation and reason outputs are each four bytes. **[binary]**
- At launch Dock calls `SLSSetDockRectWithOrientation(cid, 5, 2, rect)` once (bottom Dock, 1280×800 screen). Calculator, TextEdit and Finder then read rect (40, 733, 1199, 67) with **5 in the first integer out-pointer and 2 in the second**, the same order as Dock's arguments. **[mac]** By the call-site note below, 5 is a reason and 2 the orientation, so the first out-pointer is the reason and ours now matches: `SLSGetDockRectWithOrientation(cid, CGRect *, int32_t *reason, int32_t *orientation)`, void in Big Sur. **[inferred]**
- `SLSGetDisplaysWithUUID(CFUUIDRef, uint32_t max, CGDirectDisplayID *displays /* may be NULL */, uint32_t *count)` returns void. It writes `*count = 0` and, if `max != 0` and `displays` is non-NULL, `displays[0] = 0`. It then reads the UUID bytes with `CFUUIDGetUUIDBytes`, collects the active displays with that UUID, and writes `min(matches, max)` to `*count` and that many IDs to `displays`. **[binary]**
- `SLSGetPotentiallyActiveDisplayList(uint32_t max, CGDirectDisplayID *displays /* may be NULL */, uint32_t *count)` returns a CGError and zeroes `*count` and `displays[0]` first, then fills like the active list. **[binary]**
- `SLDisplayIsOnline(CGDirectDisplayID)` returns a `uint32_t` from the shared display query with selector 2; it returned 1 for the main display on the VM. **[binary]** **[mac]**
- Dock calls `SLSGetPotentiallyActiveDisplayList` twice, `(0, NULL, &count)` and then `(count + 5, buf, &count)`, before it creates its desktop picture window; a count of 0 makes it skip the display queries that precede `SLSNewConnection`. **[mac]**
- Big Sur `20G1443` Dock sends orientation codes 2, 3, and 4 to `SLSSetDockRectWithOrientation`. The reconstructed HIServices header assigns those values to Bottom, Left, and Right. It also lists Top as 1, which this Dock call site does not emit. **[binary]** **[inferred]** [CoreDockPrivate.h](https://github.com/rcarmo/qsb-mac/blob/master/QuickSearchBox/externals/UndocumentedGoodness/CoreDock/CoreDockPrivate.h)
- The same Dock call site passes reason separately from orientation. Its callers supply 1, 4, and 5 on several paths. The older `SLSSetDockRectWithReason` wrapper supplies zero for the extra orientation argument. The binary establishes these values but leaves the reason names unresolved. **[binary]**
- AppKit reads a 0xd4-byte mode description and also asks for an older 0x84-byte layout with timing fields at `0x74`. The offsets we fill are in [`display.rs`](https://github.com/ALinuxPerson/sugarplum/blob/1dfc727/crates/skylight/src/display.rs). **[binary]** **[run]**
- HIToolbox sizes stack buffers from the display count (`SLGetActiveDisplayList`, `CGGetDisplaysWithPoint`). A stub that reports success without writing the count crashes the caller. **[run]**
- `SLSServerMightHaveAcceleration` returns a one-byte bool (`setne al` or `xor eax, eax`). **[binary]** It was false in every call on the `GPU=off` boot. **[mac]**
- The VM's main display ID is `0x5b81c5c0`, not a small integer. `SLDisplayCopyAllDisplayModes` returns a real array of mode objects; the one AppKit queried was 640×480 with IOFlags `0x0200040b`. **[mac]**
- MonitorPanel's `-[MPDisplay refreshModes]` gets the mode count with `SLSGetNumberOfDisplayModes(display, int32_t *count)`, then fills `count` records of 0xd4 bytes with `SLSGetDisplayModeDescriptionsOfLength(display, buf, int32_t *count, int32_t length)`. The second call takes the capacity in `*count`, zeroes it, and writes back how many it filled. MonitorPanel then sizes a dictionary from that count. **[binary]** **[run]**
- `SLSDisplayManagerRegisterPowerStateNotificationOptions(callback, refcon, uint32_t options, dispatch_queue_t)` returns `kCGErrorFailure` (1001) without a queue or without an option bit in `0x3c6`. **[binary]**
- SkyLight's brightness and power-state notification keys are `CFString`s. Most equal their symbol name without the `k`, but `kSLSPowerStateNotificationEvent` is `DisplayPowerStateChangeEvent` and the two accessibility keys have a `com.apple.SkyLight.` prefix. `kSLSSpaceAbsoluteLevel*` are `int32_t` values from 0 (Default) to 600 (VoiceOver). **[binary]**

## Spaces

- WindowServer keeps the state and Dock manages it. **[inferred]**
- Management mode 1 is "displays have separate Spaces", the Big Sur default. Space types: 0 user, 2 system, 4 full screen, and 3 for a Space that a connection made and that goes with it. **[binary]**
- The reconstructed `CGSSpaceMask` uses bits 0, 1, and 2 for current, other, and user Spaces, plus bit 16 for visibility. **[inferred]** Hammerspoon passes the combined low three bits to `SLSCopySpacesForWindows`. On Big Sur bit 3 selects the Spaces that belong to a connection, such as Dock's, which no other bit does; a mask needs one of bits 0 and 1 and one of bits 2 and 3 to select anything. **[mac]** **[binary]** [CGSSpace.h](https://github.com/NUIKit/CGSInternal/blob/master/CGSSpace.h) · [Hammerspoon Spaces implementation](https://github.com/Hammerspoon/hammerspoon/blob/master/extensions/spaces/libspaces.m)
- Dock creates two Spaces at launch with `SLSSpaceCreate(cid, 1, dictionary)`, which returned 7 and 8. **[mac]**
- `SLSCopyManagedDisplaySpaces` returns, per display, `Display Identifier` (the display UUID string), `Current Space` and `Spaces`. Each Space has `ManagedSpaceID`, `id64`, `type`, `uuid` and `wsid`. **[binary]** **[run]**

## Which SkyLight functions apps call at launch

Big Sur `20G1443`, software rendering (`GPU=off`), from the [SkyLight tracer](../../harness/macos-probe/README.md) on December 20, 2026.

- SkyLight exports 1502 functions; no two share an address, so interposing one name never catches another **[binary]**. The `CGS*` names apps such as Dock import are not SkyLight's: CoreGraphics exports them and calls the `SLS*` function **[binary]**.
- `DYLD_INSERT_LIBRARIES` interposing reaches calls made from AppKit, HIToolbox and CoreGraphics inside the shared cache, and from launchd agents when the variable is set with `launchctl setenv` in the GUI domain before the job restarts **[mac]**.
- A launch plus a few idle seconds of Calculator, TextEdit, Finder and Dock calls 236 distinct SkyLight functions (Calculator 177, TextEdit 136, Finder 185, Dock 79, tracer records included) **[mac]**. Our SkyLight exports 109 of them; the other 127 reach Darling's stock stubs.
- The most frequent of those 127: `SLPixelAccessRelease` (all four apps), the `SLSDevice*` family (`GetResolution`, `GetGeometry`, `GetProfile`, `Lock`, `Unlock`; Calculator and Finder), tracking and structural regions (`SLSAddTrackingRegion`, `SLSStructuralRegionSetEventMask`, `SLSTrackingRegionSetIsEnabled`, `SLSRemoveStructuralRegion`), `SLSRegisterConnectionNotifyProc` (all four) and the gesture submask pair **[mac]**.
- `SLSAddTrackingRegion` returns a new region ID in `rax` (TextEdit: `0x139e`, `0x139f`, …), after which AppKit enables each region (`SLSTrackingRegionSetIsEnabled`) and sets structural regions and their event masks (`SLSStructuralRegionSetEventMask`, `…SetShape`, `…SetClippedByWindow`, `SLSRemoveStructuralRegion`). **[mac]** Darling's stock stub returns 0, and TextEdit then makes none of the follow-up calls, so tracking areas and cursor rectangles never reach WindowServer. **[run]**
- Window properties set during these launches (`SLSSetWindowProperty`): `SpacesUnmovable` (true on Finder's desktop window, false elsewhere), `SetsCursorInBackground` false on the menu bar image window, `kCGSWindowTitle` on each Dock window (`Desktop Picture - DefaultDesktop.heic`, `LPSpringboard`, `Dock`) and `CaptureOnlyEventRegion` true on Dock's two windows. No fade key. **[mac]**
- TextEdit fades its first document window in: seven steps over about 190 ms, each a `SLSSetWindowTransformAtPlacement` plus `SLSSetWindowAlpha` (0.05 up to 1) between `SLSDisableUpdateToken` and `SLSReenableUpdateToken`. **[mac]**
- `SLSDisableUpdateToken` returns a 64-bit token; `SLSReenableUpdateTokenWithSeed` gets its low 32 bits and a NULL third argument, and returns nothing useful. AppKit pairs them around shadow, alpha and transform changes. **[mac]**
- `SLSCreateLayerContext` is called once per app at launch, as QuartzCore's capability probe (cid `0x21cef90`, NULL pointers), and real SkyLight returns the cid. AppKit windows then get `SLSSetWindowLayerContext`. **[mac]**
- Dock builds its three windows without AppKit: each gets one full-screen surface (`SLSAddSurface`, `SLSSetSurfaceBounds` 1280×800, `SLSSetSurfaceOpacity` 0, `SLSBindSurface` kind 4 to a context ID, `SLSOrderSurface` place 1). Dock made no flush and no update-token call in the trace, so WindowServer draws those contexts itself. Our run-loop repaint observer is the stand-in for that. **[mac]** **[inferred]**
- Every AppKit app registers the same connection notifications at launch (`SLSRegisterConnectionNotifyProc(cid, proc, type, refcon)`, by argument registers): types 904–907 together with `SLSPackagesEnableConnectionWindowModificationNotifications` and `…OcclusionNotifications`, then 102, 103, 1200, 1201, 101, 119, 121, 125, 912, 913, 1504, 1205 (four-character refcon `dck5`) and 760 (`shch`). Activation adds 115 (`dcf2`), 119 (`dcpc`), 118 (`dcfg`), 121 (`dasc`), 761 (`shds`), 762 (`shen`), 1308 and 1401 (Finder registers 1401 at launch). `SLSRegisterNotifyProc(proc, type, refcon)` gets 1511 at launch and 203 and 206 at activation. Dock adds 1500–1503, 750, 751, 106, 107, 1411–1414 and 1418–1422, and posts 1200 and 1201 with `SLSPostBroadcastNotification`. All of these reach stock stubs under Darling. **[mac]**
- Apple's apps leave through sudden termination, so an `atexit` handler in an inserted library does not run when they quit **[mac]**.
- Darling's dyld, like Big Sur's, ignores an interpose entry whose target is a weak symbol that is missing, so one tracer build loads on both **[binary]** for Darling's source, **[run]** for Calculator.
