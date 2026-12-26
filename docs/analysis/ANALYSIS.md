# Sugarplum: combined feasibility analysis

*2026-12-07. Merges three independent research passes: `CLAUDE_ANALYSIS.md`, `CODEX_ANALYSIS.md` and `GEMINI_ANALYSIS.md`. None of them ran any Big Sur binaries; everything here comes from public sources. Where the three disagree, this document says so and says which reading it adopts. The five claims none of them checked were verified on 2026-12-07; see "Verification results" at the end.*

The [roadmap](../../ROADMAP.md) supersedes the original milestone estimates below. The [current handoff](../../HANDOFF.md) records the verified x86_64 VM and native Wayland workflow. The initial hardware and display decisions are preserved in the [bring-up archive](../archive/debian13-laptop.md#historical-host-notes).

**Goal:** do for macOS what [win4wine](https://github.com/mikuta0407/win4wine) does for Windows XP/7: run Apple's real shell (Finder, Dock, menu bar, and whatever stands in for WindowServer) as a Linux desktop on top of [Darling](https://github.com/darlinghq/darling), starting with macOS Big Sur (11.x).

## Verdict

It's a credible research project. It isn't a port, and it's much bigger than win4wine.

- **Apple's WindowServer can't be run. It has to be replaced.** All three analyses agree. The work is a new SkyLight client library plus a compositor on Wayland or X11, filling the role that `winex11.drv`/`win32u` fill for Wine.
- **Nobody has publicly shown Apple's Big Sur Finder, Dock or WindowServer running under Darling.**
- How hard is it? The three put it differently. Claude says "possible in principle". Codex says "credible research target, unproven". Gemini says "not realistically feasible today, multi-year". These are differences of framing, not of fact. Getting a first window is a weeks-scale spike. A full Aqua session is a multi-year effort.
- **"Darling targets Big Sur" is only partly true.** Darling brought its *open-source* Apple components up to macOS 11.5 in 2023. Its GUI stack (AppKit, CoreGraphics) is its own implementation, not Apple's, so Darling's Big Sur baseline doesn't mean Big Sur's shell will run.

## Why win4wine works, and where the analogy breaks

| | win4wine (XP/7 on Wine) | Sugarplum (Big Sur on Darling) |
|---|---|---|
| Translation layer | Wine has implemented almost all of the Win32 GUI (`user32`, `gdi32`, `comctl32`, `uxtheme`, `shell32`) over about 30 years. | Darling's AppKit is Cocotron-based and its SkyLight is entirely stubs. No equivalent of `user32` exists. |
| What the shell is | `explorer.exe` is an ordinary Win32/COM app that runs on top of `user32`/`gdi32`. It isn't the display server. | The shell is split across WindowServer (a hardware-coupled compositor), Dock, Finder, SystemUIServer and ControlCenter, held together by private Mach/XPC protocols. |
| Mixing native and replacement libraries | Wine's per-DLL overrides (`native,builtin`) work because DLL boundaries are stable and documented. | Apple frameworks share private structures and Objective-C runtime internals. Darling's new "library cache" work suggests mixing can be done (see below). |
| Linux window integration | A large set of Wine patches, plus its own X11 window manager (`bridge-wm`, which uses Win32 proxy windows) and a patched labwc for Wayland. | Nothing exists yet. A SkyLight-speaking server would have to show Linux windows to the Dock. |
| Apple/Microsoft files | None are shipped. `scripts/setup.sh --media <ISO>` extracts them from the user's own media. Windows binaries are never modified. | Must work the same way. See Licensing. |
| Session | LightDM greeter, session supervisor, fallback to Wine's explorer. ReactOS and Windows 7 shells as options. | Planned for later stages. |

*Patch count (verified):* the repository has **218** Wine patches in `wine/patches/`, and the README says "Wine 11.0 + 218 本のパッチ". It also has 5 wlroots patches and 1 labwc patch. The count is growing fast (163 on Nov 30, 218 on Dec 6), so Gemini's ~151 came from an earlier snapshot.

## Where Darling stands (2026-12-07)

- **AppKit is Darling's own, based on Cocotron.** Apple's Finder and Dock link against the real AppKit and rely on its private behaviour (SPIs), so they won't run on Cocotron.
- **SkyLight is empty (verified).** `src/private-frameworks/SkyLight/src/SkyLight.m` contains exactly 1,435 functions, and every one is a stub that returns NULL and prints `STUB: ...` when `STUB_VERBOSE` is set. Among them are `SLSMainConnectionID`, `SLSNewWindow`, `SLSCopyManagedDisplaySpaces` and nine `SLSSetMenuBar*` functions. The framework's 14 Objective-C classes (`SLSessionOwner`, `CGXConnectionBox`, `SLDataTimeline*`, …) are placeholders that forward every message to a generic stub. They were regenerated on 2026-11-11.
- **There's no WindowServer, Dock, menu bar or desktop session.** Apps draw directly to X11 or Wayland. Metal is emulated on Vulkan, and there's a new Metal shader compiler (MSLC). Upstream is moving more windowing into CoreGraphics and SkyLight ([issue #937](https://github.com/darlinghq/darling/issues/937)). That issue also covers a Wayland global-menu path, which needs compositor support and a menu registrar.
- **Darling's Finder isn't Apple's Finder.** It's a small file manager whose main job is copying apps out of DMG images. Darling also has its own System Preferences and ships Apple's open-source TextEdit and Console.
- **The project is active.** Steam, VLC, WebKit and several games run. ARM64 support is experimental (x86 apps run through FEX).

### The key lead: the "macOS library cache"

Darling's [Dec 3, 2026 post](https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9) has a section, "Using the macOS Library Cache", about a contributor's two-week proof of concept "that runs macOS applications, such as Notes, using the macOS library cache". It "lets us draw the line between Darling's own libraries and macOS libraries wherever we want", and it also lays groundwork for running Catalyst apps. A later section says Xcode 26.3 reached its welcome window, and the screenshot caption says "it was taken on ARM64 Linux, and Xcode was using native Apple libraries from the library cache described above." That's exactly the mechanism this project needs.

What the post *doesn't* say (verified by reading it in full):
- **It never mentions the dyld shared cache.** Codex's "Apple libraries from the macOS dyld shared cache" is an assumption. "macOS library cache" probably means it, but the post doesn't confirm that.
- It doesn't say which macOS version the libraries came from, how they were obtained, which libraries were Apple's, or how to enable the feature.
- It doesn't give the Notes demo's host architecture. Only the Xcode demo is stated to be on **ARM64 Linux**.
- **It doesn't call the library cache temporary.** "We're working on removing the need for these, so that Xcode can run on Darling's own implementations" is about Xcode's dependence on Apple's libraries, not about removing the mechanism. Claude's original analysis overstated this.
- It suggests Notes may use Darling's own AppKit. The same post credits Darling's Cocotron AppKit with faster scrolling "in applications like Notes". If so, the PoC loads some Apple libraries under Darling's AppKit, not Apple's AppKit. That's the reverse of what this project needs, so don't assume the PoC already loads real AppKit.

**The code isn't public.** There's no matching branch in `darlinghq/darling`. Searching PRs and issues for "library cache" finds nothing relevant, and a code search across the whole `darlinghq` org finds nothing either. Recent commits to `darling` and `darling-dyld` don't mention it. The org does have related tooling: [`darlinghq/LibrarySymbols`](https://github.com/darlinghq/LibrarySymbols) contains a `dyld_shared_cache_extractor.rs` and `location/shared_cache.rs`, which `darling-docs/src/contributing/generating-stubs.md` refers to. It's apparently used to generate stubs. It hasn't been evaluated here.

*Conflict resolved:* Gemini states that Darling can't load Apple's shared cache and that mixing libraries is "almost all-or-nothing". This document treats that claim as out of date, and the issues it cites don't support it (see Verification results). The shared cache is still a hard problem (see below), but upstream has shown a route around it.

## Architecture: replace WindowServer, don't port it

`/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer` is a thin launcher. In Big Sur 11.7.11 its x86_64 slice is 191 KB, links only SkyLight and libSystem, and imports a single SkyLight symbol, `_SLXServer`. The server itself lives inside SkyLight, which talks directly to IOKit (`IOAccelerator`, `IOFramebuffer`, `IOHIDFamily`), CoreDisplay, Metal and IOSurface. To run it, Darling would have to emulate Apple's GPU, display and HID driver stack. win4wine doesn't run `win32k.sys` or `dwm.exe` either; Wine replaces them.

Proposed layering:

| Layer | Source |
|---|---|
| Finder, Dock, SystemUIServer, ControlCenter | Real Apple binaries from the user's Big Sur installer |
| AppKit, CoreGraphics, QuartzCore, CoreUI, HIToolbox, LaunchServices, IconServices, … | Real Apple frameworks from Big Sur's dyld shared cache (via extraction or Darling's library cache) |
| **SkyLight (client side)** | **New:** accepts the same private `SLS*`/`CGS*` calls |
| **Window server / compositor** | **New:** a Wayland compositor (e.g. wlroots-based) or an X11 backend. It speaks SkyLight's Mach protocol and shows native Linux windows to the Dock and window list. |
| libSystem, Mach, launchd, IOKit stubs | Darling |
| Kernel | Linux |

## Hard parts

1. **The dyld shared cache.** Since Big Sur, frameworks aren't separate files on disk. Extracting them breaks shared Objective-C selectors, pre-resolved stubs and chained fixups, and the extracted libraries can clash with Darling's own `libSystem`, `libobjc` and `CoreFoundation`. Tools: `ipsw dyld extract`, Apple's `dyld_shared_cache_util`, `jtool`. DyldExtractor is archived and iOS-only. Darling's library cache may sidestep extraction entirely.
2. **How windows reach the screen. This is the biggest unknown.** Big Sur's AppKit hands windows to WindowServer as Core Animation layer trees. The Dock composites live windows from other processes through `CAContext`/`CALayerHost`, backed by IOSurface Mach ports. The new server would have to host or replace QuartzCore's render server and provide IOSurface sharing between processes. Darling's Metal-on-Vulkan work may help. None of the three analyses has a concrete answer here.
3. **The menu bar is partly server-side** (the `SLSSetMenuBar*` family): apps send their menus to the server, which draws them. The menu bar also involves HIToolbox and loginwindow.
4. **The Dock is a privileged client.** It owns Spaces, Mission Control, wallpaper, Launchpad, minimizing and app switching through hundreds of private calls.
5. **Finder depends on a lot of private code.** That includes private frameworks (`DesktopServicesPriv`, `FinderKit`, `QuickLookUI`, `CloudDocs`, `FileProvider`, Metadata/Spotlight, LaunchServices, the Swift runtime) and XPC daemons (`lsd`, `coreservicesd`, `iconservicesagent`, `cfprefsd`, `distnoted`, `tccd`). The desktop itself is a desktop-level window that also needs DiskArbitration and FSEvents.
6. **ControlCenter** is new in Big Sur and largely SwiftUI. It replaces many SystemUIServer menu extras.
7. **There's little documentation.** Public material is limited to partial header collections ([cgsinternal](https://github.com/uikit0/cgsinternal), last updated for Lion) and scattered write-ups. SkyLight's Mach protocol is undocumented and changes between releases.

## Components and milestones

| Component | Feasibility today | Milestone |
|---|---|---|
| Simple Apple app (Calculator, TextEdit) | Hard. Best place to start. | Draws its own window on Linux and takes mouse and keyboard input. |
| Finder | Very hard | Opens a local folder, draws its contents, handles pointer and keyboard input, and still works after a relaunch. |
| Menu bar | Hard | Shows the active app's menus first, then system menu extras. |
| Dock | Very hard | Renders, launches and reactivates a Darling app. Mapping native Linux apps (identity, window state, focus) comes later. |
| ControlCenter | Blocked for now | Depends on SwiftUI and many private frameworks. Leave it until last. |
| Apple's WindowServer binary | Effectively impossible | Not a goal. Build only the SkyLight behaviour that Finder and Dock actually use. |

## Licensing

- **Apple's licence only allows macOS on Apple-branded computers.** That's stricter than Windows' terms. Running Linux on Mac hardware (an Intel Mac, or Asahi Linux) is arguably less of a problem. Get real legal advice before publishing. See the [Big Sur licence](https://www.apple.com/legal/sla/docs/macOSBigSur.pdf).
- **Don't ship Apple files.** Copy win4wine: extract them from the user's own `InstallAssistant.pkg` into git-ignored directories.
- **Keep the project separate from upstream Darling.** Darling is clean-room. Its contributor rules (`AGENTS.md`, Nov 2026) forbid "us[ing] disassembly to produce matching code" and ask for "the documented contract rather than hacks for a single application". Reverse-engineered SkyLight behaviour probably won't be accepted upstream.

## Target platform

*Runtime host and display updated after the December 11, 2026 VM verification.*

| | Target | Why |
|---|---|---|
| Linux | **Debian 13 (trixie), x86_64** | Darling's build instructions require 64-bit x86 Linux; ARM64 is experimental. Darling ships only `.deb` packages (release v0.1.20260608), its CI builds `.deb`s, and it documents Debian 11, 12, 13 and testing. win4wine is tested only on a fresh Debian 13, so its greeter, session supervisor and wlroots/labwc patches match Debian 13's package versions. |
| Hardware | **Apple Silicon-hosted Debian 13 x86_64 VM** | The VM passed the standalone Calculator and paired TextEdit/Calculator tests. Smithay used `virgl (Apple M3)`. |
| macOS | **Big Sur (11.x), Intel build, one pinned version** | Big Sur has x86_64 builds of everything, and Darling's open-source components already match 11.5. Its shell is the simplest version of the current design: the first ControlCenter release, with no Stage Manager, desktop widgets or Liquid Glass. |
| Display | **Smithay nested on KDE Wayland** | Apps run on Apple's SkyLight. The Mach relay carries its messages to the compositor over a Unix socket, and an inserted library reads the windows' pixels back into shared memory. |

**Pinned media (inspected 2026-12-07).**
- **Installer:** Apple's `InstallAssistant.pkg` for **macOS Big Sur 11.7.11 (build 20G1443)**. The package ID is `com.apple.pkg.InstallAssistant.macOSBigSur` 20.6.1443, it's signed as "Apple Software", and its SHA-256 is `ee6cbf27…3dcc4`.
- **It covers both architectures.** It supports both Apple Silicon and Intel Macs, and its system payload includes `dyld_shared_cache_x86_64`, `dyld_shared_cache_x86_64h` and `dyld_shared_cache_arm64e`.
- **Layout:**
  - `SharedSupport.dmg` (an HFS+ image) contains an OTA-style zip.
  - The zip's `AssetData/payloadv2/payload.000–026` chunks are pbzx-compressed XZ frames holding Apple Archive (YAA1) records.
  - `ipsw` v3.1.750 extracts the cache and individual files from that zip. It has one bug: `TMPDIR` must be on the same filesystem as the output folder.
- **The x86_64 cache is a single 2.45 GB file** with no subcaches. It contains AppKit, SkyLight, QuartzCore, CoreGraphics, HIToolbox, DesktopServicesPriv, FinderKit and SwiftUI (2,003 images in total).
- **Calculator, Finder, Dock, SystemUIServer, ControlCenter and WindowServer are all universal binaries** (`x86_64 arm64e`).
- **Size of the dependency lists:** Calculator's x86_64 slice links only 12 libraries (AppKit, Cocoa, QuartzCore, CoreGraphics, ApplicationServices, Foundation, CoreFoundation, libobjc, libSystem, and the private SpeechDictionary, SpeechObjects and Calculate). Finder links 68 and Dock 56.

**Checkpoint for the macOS version.** SkyLight's private interface changes between releases, so the project must stay on one version. Darling's GUI work is moving towards current macOS: the library-sharing demo ran Xcode 26.3, probably with libraries from a recent macOS. If the Darling developers say that work only handles recent macOS (step 1 of the plan), switch to **macOS 26 Tahoe**. It's the last release Apple supports on Intel Macs, so it's the newest version with x86_64 builds. Don't switch for any other reason, because Tahoe's shell uses much more SwiftUI and many more private frameworks.

## Original 2–4 week spike plan

This is the December 7 research plan. Current tasks are in the [roadmap](../../ROADMAP.md).

The plan measures before it builds. The aim is to find where things first break, then build the smallest shim that gets past that point.

1. **Ask before building.** The code isn't public, so ask the Darling developers on Discord about the library-cache proof of concept:
   - Is it the dyld shared cache?
   - Which libraries does it take from Apple? Does Notes use Apple's AppKit or Darling's?
   - Does it work with an **x86_64 Big Sur** cache, or only ARM64 or current macOS?
   - Will it be published?
2. **Pin the environment.** Use one Intel Big Sur build and one Darling commit on a fresh Debian 13 x86_64 install (see Target platform), inside a nested X11 session (X11 has standard window-management hooks, [EWMH](https://specifications.freedesktop.org/wm/latest/)). For every run, record the macOS build, CPU slice, Darling commit and graphics backend.
3. **Check the display path.** Confirm that a small Cocoa app built locally renders under stock Darling.
4. **Load real AppKit.** Get Big Sur's frameworks through extraction or the library cache. Launch Apple's **Calculator** with `STUB_VERBOSE=1`. Classify the first reproducible failure: library loading, framework start-up, session-service lookup, or rendering. The `STUB:` log lists the SkyLight calls that are really needed.
   - *Optional control experiment:* run Catalina's Calculator, which loads its libraries from loose dylibs. If Catalina gets further than Big Sur, the shared cache is the blocker, not AppKit.
5. **List Finder's requirements early.** List the Mach-O dependencies of Apple's Finder, launch it, and capture its loader and crash logs. Even if it fails, the log shows what Finder-specific compatibility work is needed.
6. **Write a minimal SkyLight shim:** a connection ID, one window, its contents shown as an image on X11/Wayland, and forwarded mouse and keyboard input.
7. **Done when** Apple's real Calculator draws its own window on Linux. A reproducible, well-classified failure still counts as a useful result.

If step 7 works, the next stages are: the Finder milestone, then the menu bar, then the Dock, then Finder's desktop, then a full session (greeter, supervisor, fallback shell) like win4wine's.

### Fallback

If the spike stalls, do the equivalent of win4wine's ReactOS option. Build an Aqua-style shell natively, or on Darling's Cocotron AppKit and Finder, using artwork extracted from the user's Big Sur install (CoreUI `Assets.car`, Dock resources). [ravynOS](https://github.com/ravynsoft/ravynos) (clean-room Cocoa, global menu bar, Dock, file manager) is a reference for this approach. It wouldn't be the real shell, but it can be built.

### Considered and rejected

- **Switching the main target to an earlier macOS (10.13–10.15).** Gemini proposed this because those versions have loose dylibs, no SwiftUI ControlCenter and smaller dependency graphs. It's rejected as the main target because the goal is Big Sur, and Darling's own work is moving forward to current macOS. It's kept only as the control experiment in step 4.
- **A Big Sur VM (QEMU/KVM, Looking Glass) with seamless windows.** It's rejected because it uses no Darling. It runs the real XNU kernel instead of translating it.

## Verification results (2026-12-07)

| Claim | Result | How it was checked |
|---|---|---|
| Darling's library-cache PoC can serve Big Sur x86_64 | **Unresolved; partly corrected.** The code isn't public. The post doesn't mention the dyld shared cache or call the mechanism temporary. Only the Xcode demo's host (ARM64 Linux) is stated. | Read the Dec 3 post in full. Searched `darlinghq` branches, PRs, issues, org-wide code and recent commits. |
| win4wine has 218 Wine patches (Claude) or ~151 (Gemini) | **218 is correct.** The README says the same. ~151 was an older snapshot; the count was 163 on Nov 30. | Repository tree via the GitHub API, the README, and file counts at earlier commits. |
| All ~1,435 functions in `SkyLight.m` are stubs | **Confirmed: exactly 1,435, all stubs.** The 14 Objective-C classes are forwarding placeholders as well. | Downloaded the file and counted the `STUB:` bodies. |
| Issues #268, #1258 and #1411 show Darling can't load Apple's shared cache (Gemini) | **Not supported.** #268 is an unrelated 2017 fix to `setup-ld-so.sh`. #1258 ("dyld cache load error: shared cache file open() failed") was closed in Oct 2023. #1411 ("Missing AVFAudio Library") was closed in Dec 2025. All three are closed. #1196 (AppKit symbol missing), which Claude cited, is still open. | `gh issue view`. |
| Big Sur's WindowServer is a thin launcher, with the server inside SkyLight | **Confirmed on Big Sur 11.7.11.** Its x86_64 slice is 191 KB, links only SkyLight and libSystem, and imports a single SkyLight symbol, `_SLXServer`. macOS 27.2 has the same structure (209 KB). | `otool -L`/`nm -u` on the binary extracted from the installer, and on this Mac. |

## Sources

- win4wine: https://github.com/mikuta0407/win4wine
- Darling: https://github.com/darlinghq/darling. SkyLight stubs: `src/private-frameworks/SkyLight/src/SkyLight.m`
- Darling issue #937 (AppKit backend, CoreGraphics/SkyLight, Wayland menus): https://github.com/darlinghq/darling/issues/937
- Darling issue #1196 (AppKit/dyld cache): https://github.com/darlinghq/darling/issues/1196
- Darling blog:
  - https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9
  - https://blog.darlinghq.org/2026/11/16/appdb-and-old-games
  - https://blog.darlinghq.org/2026/11/08/development-update-q4-2026
  - https://blog.darlinghq.org/2023/08/21/progress-report-q2-2023
- Darling (Wikipedia): https://en.wikipedia.org/wiki/Darling_(software)
- Apple, Big Sur 11.0.1 release notes: https://developer.apple.com/documentation/macos-release-notes/macos-big-sur-11_0_1-release-notes/
- Apple, Quartz Window Services: https://developer.apple.com/documentation/coregraphics/quartz-window-services
- Apple, Big Sur software licence: https://www.apple.com/legal/sla/docs/macOSBigSur.pdf
- blacktop/ipsw (OTA and dyld_shared_cache extraction): https://github.com/blacktop/ipsw
- Extracting libraries from dyld_shared_cache: https://worthdoingbadly.com/dscextract/
- The Apple Wiki, dyld_shared_cache: https://theapplewiki.com/wiki/Dev:Dyld_shared_cache
- Objective-See on SkyLight: https://objective-see.org/blog/blog_0x2C.html
- Eclectic Light, WindowServer explainers: https://eclecticlight.co/2025/12/13/explainer-windowserver-2/, https://eclecticlight.co/2020/06/08/windowserver-display-compositor-and-input-event-router/
- darlinghq/LibrarySymbols (includes a dyld shared cache extractor): https://github.com/darlinghq/LibrarySymbols
- cgsinternal headers: https://github.com/uikit0/cgsinternal
- ravynOS: https://github.com/ravynsoft/ravynos. Roadmap: https://wiki.ravynos.com/roadmap
- Extended Window Manager Hints: https://specifications.freedesktop.org/wm/latest/
- Parallels, graphics in macOS VMs: https://kb.parallels.com/124095
