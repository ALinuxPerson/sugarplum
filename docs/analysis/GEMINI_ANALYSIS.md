# aqua4darling Feasibility Analysis: Running macOS Big Sur's Aqua Shell on Linux via Darling

## Short Answer

Running macOS Big Sur’s **actual** `WindowServer`, `Dock.app`, and `Finder.app` on Linux through Darling is **not realistically feasible today**—and is orders of magnitude harder than `win4wine`.

While Darling does target a **macOS 11 (Big Sur)** baseline for its Darwin/XNU environment and `SystemVersion.plist`, its Big Sur compatibility is mostly at the **CLI, Mach, POSIX, and syscall layer** (`darlingserver`). Its GUI stack is still experimental, and macOS’s Big Sur desktop shell has several architectural cliffs that don't exist in Windows XP/7 on Wine.

---

## 1. Why `win4wine` Works — and Why the Analogy Breaks for Darling

Understanding why `win4wine` (`mikuta0407/win4wine`) succeeded makes the gap with Darling immediately obvious:

| Dimension | `win4wine` (XP/7 on Wine) | `aqua4darling` (Big Sur on Darling) |
| :--- | :--- | :--- |
| **Translation layer maturity** | Wine has ~30 years of mature Win32 GUI (`user32`, `gdi32`, `comctl32`, `uxtheme`, `shell32`, `winex11`/`winewayland`). | Darling’s GUI stack (`darling-cocotron` / `darling-appkit-gui` + early Vulkan-backed `darling-metal`) is experimental; even simple apps like `TextEdit`/`Stickies` are fragile. |
| **What the shell actually is** | Windows XP’s `explorer.exe` is **not** the display server or window manager kernel—it is a regular Win32/COM app drawing the desktop, taskbar, and file windows on top of `user32`/`gdi32` (which Wine already provides). | macOS splits the shell across `WindowServer` (a hardware-coupled compositor), `Dock.app`, `Finder.app`, `ControlCenter.app`, and `SystemUIServer`, tied together by undocumented Mach/XPC protocols and private frameworks. |
| **Mixing native + open-source libs** | Wine supports granular DLL overrides (`shell32=native,builtin`) because Win32 DLL boundaries are stable and well-documented. | macOS system frameworks (`AppKit`, `QuartzCore`, `SkyLight`, `CoreGraphics`, `Foundation`, `libSystem`) share private structs, ObjC runtime internals, and Mach RPC formats—almost all-or-nothing. |
| **Linux window integration** | `win4wine` uses ~151 Wine patches + `bridge-wm` (X11) / patched `labwc` (Wayland) to wrap Linux windows as Win32 `HWND`s so `explorer.exe` manages them. | macOS has no equivalent of `user32` in Darling; you would have to build a full `SkyLight`/`WindowServer` Mach server bridging Linux windows into Apple’s private compositor protocol. |

---

## 2. The 6 Major Technical Blockers for Big Sur’s Shell

### 1. `WindowServer` cannot simply be "ported" to run on X11/Wayland
In Big Sur, `WindowServer` (`/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer`) is not a normal GUI app—it is macOS’s equivalent of **Xorg + Mutter/KWin + DRM/KMS + libinput** rolled into one privileged daemon. It talks directly to:
* **IOKit** (`IOAccelerator`, `IOFramebuffer`, `IOHIDFamily`) for GPU, display, and raw input hardware
* **CoreDisplay** for monitor topology, Retina scaling, and modesetting
* **Metal** (`MTLCompilerService`) for GPU compositing, shadows, and blur passes
* **IOSurface** for zero-copy GPU texture sharing across processes

To run Apple’s *real* `WindowServer` binary, Darling would have to emulate Apple’s kernel GPU/framebuffer/HID driver stack in `darlingserver`. Even `win4wine` doesn't run Windows’s `win32k.sys` or `dwm.exe`—Wine replaces them.

### 2. `SkyLight.framework` & cross-process CoreAnimation (`CAContext` / `IOSurface`)
Big Sur’s `Dock.app` (which also owns **Mission Control, Spaces, Wallpaper, Launchpad, and window minimization animations**) does not just call public AppKit APIs. It relies heavily on:
* Undocumented **`SkyLight.framework`** (`SLS*` / `CGS*`) private SPIs over Mach ports (`com.apple.windowserver.active`)
* **Cross-process CoreAnimation layer hosting** (`CAContext` / `CALayerHost`) backed by **`IOSurface`** Mach ports so `Dock.app` can composite live windows from other processes
* Darling currently lacks a working `SkyLight` compositor, a cross-process `QuartzCore` render server, and kernel-backed `IOSurface` buffer sharing.

### 3. Big Sur’s monolithic `dyld_shared_cache`
Starting in **macOS 11 Big Sur**, Apple removed loose `.dylib` files from `/System/Library/Frameworks` and `/usr/lib`. Nearly every public and private framework lives pre-linked inside `/System/Library/dyld/dyld_shared_cache_x86_64`.
* Darling does **not** currently mount or execute Apple’s proprietary Big Sur `dyld_shared_cache` directly (tracked in long-standing issues like `darlinghq/darling#268`, `#1258`, `#1411`).
* Even if you extract individual dylibs with `ipsw` or `dsc_extractor`, extracted Big Sur frameworks frequently fail to load cleanly into Darling due to ObjC selector/IMP cache optimizations, chained fixups, and ABI mismatches against Darling’s open-source `libSystem`/`libobjc`/`CoreFoundation`.

### 4. `Finder.app` pulls in a huge private framework + XPC daemon graph
Big Sur’s `Finder.app` is vastly more entangled with the OS than Windows XP’s `explorer.exe`. It depends on:
* Dozens of private frameworks (`DesktopServicesPriv`, `FinderKit`, `QuickLookUI`, `CloudDocs`, `FileProvider`, `Metadata`/Spotlight, `LaunchServices`, private `AppKit` SPIs, Swift runtime)
* Background XPC daemons (`lsd`, `coreservicesd`, `iconservicesagent`, `cfprefsd`, `distnoted`, `tccd`, `WindowServer`)
* Darling’s open-source `AppKit` (`darling-cocotron` / `darling-appkit-gui`) implements only a fraction of public Cocoa, and almost none of the private `AppKit` SPIs Big Sur’s `Finder` calls.

### 5. Big Sur’s `ControlCenter.app` & Global Menu Bar
Big Sur replaced much of the older `SystemUIServer` menu bar extras with **`ControlCenter.app`**, which relies heavily on **SwiftUI** and private frameworks. The global menu bar also coordinates across `WindowServer`/`SkyLight`, `HIToolbox`, `AppKit`, and `loginwindow`.

### 6. Licensing / Redistribution
Like `win4wine`, any project using real Apple binaries cannot ship Apple files and must extract them from a user-supplied macOS installer/image—and Apple’s macOS EULA is stricter than Microsoft’s (restricting macOS software to Apple-branded hardware).

---

## 3. Component-by-Component Feasibility (Big Sur on Darling)

| Component | Feasibility on Darling Today | Core Bottleneck |
| :--- | :--- | :--- |
| **`WindowServer`** | **Effectively impossible** to run Apple’s binary directly | Requires full IOKit GPU/display/HID kernel stack + Metal + CoreDisplay. Must be **replaced**, not ported. |
| **`Dock.app`** | **Very hard / blocked** | Heavy private `SkyLight` (`SLS*`) SPIs, `CAContext`/`IOSurface` remote layer hosting, Metal compositing, `dyld_shared_cache`. |
| **`Finder.app`** | **Very hard / blocked** | Massive private framework graph (`DesktopServicesPriv`, `FinderKit`, etc.), XPC daemon web, private `AppKit` SPIs, `dyld_shared_cache`. |
| **`ControlCenter.app`** | **Blocked** | SwiftUI + Big Sur private frameworks + `SkyLight` menu bar integration. |
| **Simple Apple apps (`Calculator`, `TextEdit`)** | **Hard, best research starting point** | Still hit `dyld_shared_cache` and private `AppKit`/XPC gaps, but far smaller dependency surface than `Finder`/`Dock`. |

---

## 4. What *Could* Be Possible (Alternative Approaches)

If you still want to pursue `aqua4darling` as a serious research/engineering project, there are three much more realistic directions than trying to run Big Sur’s `WindowServer` + `Finder` + `Dock` out of the gate:

1. **Architecture shift: Replace `WindowServer`, don’t run it**
   * Just like `win4wine` replaces `win32k`/`dwm` via Wine + `bridge-wm`/`labwc`, an `aqua4darling` project would need a **Linux-native `SkyLight`/`WindowServer` replacement** (backed by Wayland/wlroots or X11 + Vulkan/EGL) that speaks the Mach RPC protocol expected by macOS clients and proxies native Linux windows into the macOS window list.
   * That alone is a multi-year systems engineering effort, because `SkyLight`’s Mach protocol is undocumented and changes across macOS releases.

2. **Target pre-Big Sur macOS (e.g., OS X 10.6–10.11, or at latest 10.13/10.15) instead of Big Sur**
   * **Why:** Pre-Big Sur macOS still shipped **loose `.dylib` files on disk** (no mandatory `dyld_shared_cache`-only filesystem), had **no SwiftUI `ControlCenter.app`**, had much smaller `Finder`/`Dock` private framework graphs, and (in ≤10.11 / ≤10.13) could composite via OpenGL rather than mandatory Metal.
   * **Caveat:** Even Snow Leopard/El Capitan/Catalina `Finder` and `Dock` still require solving native Apple `AppKit`/`CoreGraphics` loading on Darling + building a `CGS`/`WindowServer` shim. It moves the project from *"near-impossible"* to *"ambitious multi-year reverse-engineering project."*

3. **If the goal is an authentic Aqua desktop on Linux (rather than strictly running Apple’s binaries)**
   * **Open-source Cocoa shell + Darling:** Look at how **[ravynOS](https://github.com/ravynsoft/ravynos)** approaches this on FreeBSD (clean-room Cocoa/AppKit + global menu bar + Dock + Filer, paired with a Mach-O/Darwin compatibility goal), or pair a custom Wayland compositor (`wlroots`) with open-source Aqua UI components while using Darling for macOS apps.
   * **Seamless VM approach (closest pragmatic equivalent to WinApps):** Running real Big Sur in QEMU/KVM with virtio/Looking Glass and seamless window/app forwarding gives you the *actual* `WindowServer`/`Finder`/`Dock`, though it runs a real XNU kernel rather than translating through Darling.

---

## 5. Suggested First Experiment (Feasibility Spike)

Before designing a shell or compositor bridge, the fastest way to see the exact wall firsthand is a small spike on a Linux box:
1. Build Darling (`darlingserver` + GUI stack) and confirm a tiny locally compiled Cocoa app renders.
2. Try to launch a **minimal real Apple binary** (like `Calculator.app` or `TextEdit.app`—first from macOS 10.15 Catalina where `.dylib`s exist on disk, then from Big Sur) inside Darling and trace the `dyld` / Mach / XPC / missing-symbol failures.
3. Use those concrete failure traces to decide whether to invest in **Darling `dyld_shared_cache` + native framework loading** (deep reverse-engineering) or pivot to a **custom Wayland/X11 Aqua shell**.
