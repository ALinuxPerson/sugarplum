# aqua4darling: feasibility analysis

*Research pass, 2026-12-07.*

**Goal:** do for macOS what [win4wine](https://github.com/mikuta0407/win4wine) does for Windows XP/7. That means running Apple's real shell (Finder, Dock, WindowServer and the menu bar) as a Linux desktop on top of [Darling](https://github.com/darlinghq/darling), starting with macOS Big Sur (11.x).

## Verdict

It's possible in principle, but it's a much bigger job than win4wine. win4wine's main work was patching a mature Wine. For aqua4darling, most of the work would be writing a replacement for WindowServer, because nothing like that exists yet, in Darling or anywhere else.

## Why win4wine works

- **Wine already implements almost all the APIs** that XP's `explorer.exe` and `shell32.dll` use. Even so, win4wine needed **218 Wine patches** plus its own X11 window manager ("bridge-wm", with Win32 proxy windows) to make the XP taskbar manage Linux windows.
- **It ships no Microsoft files.** `scripts/setup.sh --media <XP ISO>` pulls `explorer.exe`, `shell32.dll` and the rest out of the user's own ISO. The project's README says it never modifies Windows binaries and fixes every difference on the Wine side.
- **It's built around a whole desktop session.** It uses a LightDM greeter, a session supervisor, and a fallback to Wine's own explorer if the XP shell keeps crashing. It also offers ReactOS and Windows 7 shells as options.
- The project is LGPL-2.1+, and the Microsoft files stay Microsoft's copyright under the user's own licence.

## Where Darling stands (checked 2026-12-07)

- **AppKit is Darling's own, based on Cocotron**, not Apple's. Apple's Finder and Dock link against the real AppKit and expect its private behaviour, so a Cocotron-based AppKit won't run them.
- **SkyLight is empty.** SkyLight is the private framework every GUI app uses to talk to WindowServer. In Darling's `src/private-frameworks/SkyLight/src/SkyLight.m`, **all 1,435 functions are auto-generated stubs** that return NULL (they print `STUB: ...` when `STUB_VERBOSE` is set). That includes `SLSMainConnectionID`, `SLSNewWindow`, `SLSSetMenuBar*` and `SLSCopyManagedDisplaySpaces`.
- **There's no WindowServer, Dock, menu bar or desktop session.** Apps draw directly to X11 or Wayland. Metal works through Vulkan ("which is how we emulate Metal"), and there's a new Metal shader compiler (MSLC).
- **Darling's own Finder isn't Aqua's Finder.** It's a small utility whose "main purpose is to make it easy to get applications out of DMG disk images". Darling also has its own System Preferences (panes for Keyboard, Display, Sound, Graphics and Metal) and ships Apple's open-source TextEdit and Console.
- **The project is very active.** Steam, VLC, Cuphead, Age of Empires II and Apple's WebKit run. ARM64 support is experimental (x86 apps run on ARM64 through FEX), and support for PowerPC and Mac OS 9-era apps is planned.
- **On "Darling targets Big Sur":** Darling's open-source components were brought up to macOS 11.5 in 2023, but the project now works with Xcode 26.3, so Big Sur isn't a limit for the GUI side. It's still a sensible shell to start with: its x86_64 binaries run on ordinary PCs, which avoids arm64e pointer-authentication problems.

### The one promising lead: the "macOS library cache"

Darling's [Dec 3, 2026 blog post](https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9) describes a proof of concept that runs macOS apps such as Notes "using the macOS library cache":

> "it lets us draw the line between Darling's own libraries and macOS libraries wherever we want."
> "Some libraries can come from Darling, and others straight from macOS, with data structures passed back and forth between the two."
> "Xcode was using native Apple libraries from the library cache described above."

That's exactly the mechanism this project needs. However:

- I couldn't find its code in `darlinghq/darling` master.
- The post doesn't say which libraries came from Apple, where they come from, or how to turn it on.
- Darling says it is "working on removing the need for these", so upstream sees it as a temporary step, not something it will build on.

## The core problem: you can't port WindowServer, you have to replace it

On Big Sur, `/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer` is a tiny program. The real server code is inside SkyLight, and it talks straight to Apple's GPU drivers, Metal and CoreDisplay. Linux has no equivalent of those drivers, so **running Apple's actual WindowServer is effectively a dead end.**

The Wine-style approach:

| Layer | Source |
|---|---|
| Finder, Dock, SystemUIServer, ControlCenter | Real Apple binaries, from the user's Big Sur installer |
| AppKit, CoreGraphics, QuartzCore, CoreUI, HIToolbox, LaunchServices, IconServices, … | Real Apple frameworks, extracted from Big Sur's dyld shared cache |
| **SkyLight (client side)** | **New: accepts the same private `SLS*`/`CGS*` calls** |
| **Compositor / window server process** | **New: runs on Wayland (as a compositor) or on X11** |
| libSystem, Mach, launchd, IOKit stubs | Darling |
| Kernel | Linux |

In Wine terms, the new SkyLight and compositor do what `winex11.drv` and `win32u` do.

### Hard parts

1. **Getting the frameworks out of the dyld shared cache.** Big Sur no longer keeps its system libraries as separate files. Extraction is known to break things (shared Objective-C selectors, pre-resolved stubs). Tools: `ipsw dyld extract`, Apple's `dyld_shared_cache_util`, `jtool`. DyldExtractor is archived and iOS-only.
2. **How windows get to the screen.** In Big Sur, AppKit sends windows to WindowServer as Core Animation layer trees, so the compositor would have to host or replace QuartzCore's render server. Darling's Metal-over-Vulkan support may help. This is the biggest unknown.
3. **The menu bar is partly server-side** (the `SLSSetMenuBar*` family). Apps send their menus to the server, which draws them.
4. **The Dock is a privileged client.** It handles Spaces, Mission Control, minimizing and app switching through hundreds of private calls.
5. **Finder's desktop** is a window at desktop level, and it needs LaunchServices, IconServices, DiskArbitration, FSEvents, QuickLook and Spotlight to behave well enough.
6. **Little documentation.** The public resources are partial header collections (e.g. [cgsinternal](https://github.com/uikit0/cgsinternal), last updated for Lion) and scattered write-ups. Much of the behaviour would need reverse engineering.

## Licensing (more restrictive than for win4wine)

- **Apple's licence only allows macOS on Apple-branded computers.** That's stricter than Windows' terms. A Linux install running on Mac hardware (an Intel Mac, or Asahi Linux) is arguably less problematic. Get real legal advice before publishing.
- **Don't ship Apple's files.** Copy win4wine: extract them from the user's own Big Sur installer (`InstallAssistant.pkg`) and keep them in git-ignored directories.
- **Keep this separate from upstream Darling.** Darling is clean-room. Its contributor rules (`AGENTS.md`, Nov 2026) say "Nobody should use disassembly to produce matching code" and require implementing "the documented contract rather than hacks for a single application". Reverse-engineered SkyLight behaviour probably won't be accepted upstream.

## Plan for a first 2–4 week spike

1. Install Darling on an **x86_64** Linux machine. Ask the developers on Discord about the library-cache proof of concept: where the code is, and what it gets from macOS.
2. Extract Big Sur's x86_64 dyld cache from a user-supplied installer. Try to get **real AppKit** to start (`NSApplication` setup), with SkyLight calls logged by setting `STUB_VERBOSE=1`. This gives a list of the calls actually needed.
3. Write a **minimal SkyLight shim**: a connection ID, creating one window, an image of its contents shown on Wayland/X11, and forwarded mouse and keyboard input.
4. **Done when:** Apple's real Calculator (or another simple Big Sur app) draws its own window on Linux.

If step 4 works, the next stages are the menu bar, then the Dock, then Finder's desktop and windows, then a full session (greeter, supervisor, fallback shell) like win4wine's.

### Fallback

If the spike stalls, use the counterpart to win4wine's ReactOS option: an Aqua-style shell built natively, or on top of Darling's own Cocotron-based AppKit and Finder, using artwork extracted from the user's Big Sur install (CoreUI `Assets.car`, Dock resources). It wouldn't be the genuine shell, but it would be achievable.

## Sources

- win4wine: https://github.com/mikuta0407/win4wine
- Darling: https://github.com/darlinghq/darling. SkyLight stubs: `src/private-frameworks/SkyLight/src/SkyLight.m`
- Darling blog:
  - https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9
  - https://blog.darlinghq.org/2026/11/16/appdb-and-old-games
  - https://blog.darlinghq.org/2026/11/08/development-update-q4-2026
  - https://blog.darlinghq.org/2023/08/21/progress-report-q2-2023
- Darling (Wikipedia): https://en.wikipedia.org/wiki/Darling_(software)
- Darling issue #1196 (AppKit/dyld cache): https://github.com/darlinghq/darling/issues/1196
- Extracting libraries from dyld_shared_cache: https://worthdoingbadly.com/dscextract/
- The Apple Wiki, dyld_shared_cache: https://theapplewiki.com/wiki/Dev:Dyld_shared_cache
- Objective-See on SkyLight: https://objective-see.org/blog/blog_0x2C.html
- cgsinternal headers: https://github.com/uikit0/cgsinternal
- Parallels, graphics in macOS VMs: https://kb.parallels.com/124095
