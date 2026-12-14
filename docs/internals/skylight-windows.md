# SkyLight windows and surfaces

Build: Big Sur `20G1443`, Intel `x86_64`. Signatures and cache addresses are next to each export in [`crates/skylight-ffi/`](../../crates/skylight-ffi/src/lib.rs).

## Framework loading

- Apple's SkyLight links CoreGraphics and QuartzCore. CoreGraphics links back to SkyLight with `LC_LOAD_UPWARD_DYLIB`. **[binary]**
- The overlay links a Rust static archive with Clang. Using `objc2-app-kit` for `NSApplication` and `NSWindow` methods and `objc2-quartz-core` for `CALayer` and `CATransaction` left no AppKit or QuartzCore dependency in the final Mach-O. Class lookup still happens at runtime. Check the overlay with `otool -L` since Cargo test binaries link separately. **[binary]**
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
- Backing contexts are 8-bit premultiplied ARGB, little-endian (`CGBitmapInfo` `0x2002`). **[run]**
- A window's layer tree arrives as `SLSSetWindowLayerContext(cid, wid, CAContext *)`, an Objective-C object. `renderInContext:` on its layer draws it in software, but omits the menu material behind menu labels. **[run]**
- `SLWindowServerCFMachPort` must return a port with a send right. **[run]**

## Layer contexts and surfaces

- QuartzCore creates a `CAContext` by calling `SLSCreateLayerContext`, and drops the context on any non-zero result. **[binary]**
- It also probes that function with cid `0x21cef90` and NULL pointers. Real SkyLight answers with the cid, which selects the remote render server. Returning an error keeps rendering in the app. **[binary]** **[run]**
- A surface is added to a window, given window-relative top-left bounds (a `CGRect` passed on the stack), bound to a context ID (kind 4; kind 1 names a window) and ordered. **[binary]**
- `SLSOrderSurface` place: 1 above, -1 below, 0 out. **[binary]**

## Display

- `SLSGetDockRectWithOrientation` asks WindowServer for the Dock rectangle. In Big Sur `20G1443`, the reply carries four single-precision coordinates, which SkyLight widens to the caller's `CGRect`. The orientation and reason outputs are each four bytes. **[binary]**
- AppKit reads a 0xd4-byte mode description and also asks for an older 0x84-byte layout with timing fields at `0x74`. The offsets we fill are in [`display.rs`](../../crates/skylight/src/display.rs). **[binary]** **[run]**
- HIToolbox sizes stack buffers from the display count (`SLGetActiveDisplayList`, `CGGetDisplaysWithPoint`). A stub that reports success without writing the count crashes the caller. **[run]**
- MonitorPanel's `-[MPDisplay refreshModes]` gets the mode count with `SLSGetNumberOfDisplayModes(display, int32_t *count)`, then fills `count` records of 0xd4 bytes with `SLSGetDisplayModeDescriptionsOfLength(display, buf, int32_t *count, int32_t length)`. The second call takes the capacity in `*count`, zeroes it, and writes back how many it filled. MonitorPanel then sizes a dictionary from that count. **[binary]** **[run]**
- `SLSDisplayManagerRegisterPowerStateNotificationOptions(callback, refcon, uint32_t options, dispatch_queue_t)` returns `kCGErrorFailure` (1001) without a queue or without an option bit in `0x3c6`. **[binary]**
- SkyLight's brightness and power-state notification keys are `CFString`s. Most equal their symbol name without the `k`, but `kSLSPowerStateNotificationEvent` is `DisplayPowerStateChangeEvent` and the two accessibility keys have a `com.apple.SkyLight.` prefix. `kSLSSpaceAbsoluteLevel*` are `int32_t` values from 0 (Default) to 600 (VoiceOver). **[binary]**

## Spaces

- WindowServer keeps the state and Dock manages it. **[inferred]**
- Management mode 1 is "displays have separate Spaces", the Big Sur default. Space types: 0 user, 2 system, 4 full screen. **[binary]**
- `SLSCopyManagedDisplaySpaces` returns, per display, `Display Identifier` (the display UUID string), `Current Space` and `Spaces`. Each Space has `ManagedSpaceID`, `id64`, `type`, `uuid` and `wsid`. **[binary]** **[run]**
