# Aqua4Darling feasibility assessment

*Source research, December 7, 2026*

Running Apple’s original Big Sur Finder on Linux through Darling is a credible research target. A complete Aqua session remains unproven, and Apple’s WindowServer is the hardest component. The first milestone should be one interactive window from the original `Finder.app`, with Linux handling display and input.

## What the evidence shows

**Big Sur is a reasonable starting point.** Darling’s 2023 update brought the Apple open-source components it uses up to macOS 11.5. Higher-level frameworks such as AppKit follow Darling’s own implementation. The source baseline leaves Finder’s private framework and session dependencies to be tested. [Darling’s 11.5 source update](https://blog.darlinghq.org/2023/08/21/progress-report-q2-2023/)

**Darling has demonstrated a route for loading Apple frameworks.** Its December 2026 update reports running Apple Notes with a mix of Darling libraries and Apple libraries from the macOS `dyld` shared cache. It also showed the Xcode 26.3 welcome window on ARM64 Linux using native Apple libraries. The Finder shown in that update is Darling’s own file manager, built to handle tasks such as copying apps out of mounted disk images. This research found no public demonstration of Apple’s Big Sur Finder, Dock, or WindowServer running under Darling. [Darling’s December update](https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9/)

**win4wine provides a model for integrating the original shell with Linux.** It runs Microsoft’s Explorer on patched Wine and uses a Linux window manager and proxy windows to integrate native applications. Its experimental Windows 7 shell runs in Basic mode without Aero glass. The corresponding approach for Aqua4Darling is to run Apple’s shell clients and translate the windowing behavior they expect to a Linux backend. Darling already has X11 and Wayland paths, and upstream is working on moving more windowing behavior into CoreGraphics and SkyLight. [win4wine](https://github.com/mikuta0407/win4wine), [Darling’s AppKit backend work](https://github.com/darlinghq/darling/issues/937)

## Component milestones

| Component | Proposed milestone |
| --- | --- |
| Apple Finder | Open a local folder, draw its contents, and respond to keyboard and pointer input. This exercises Mach-O loading, framework behavior, and rendering in one workflow. |
| Apple Dock | Render the Dock and use it to launch and reactivate a Darling app. Native Linux app integration then needs a mapping for app identity, window state, and focus. |
| Menu bar and Control Center | Test the active app’s menu first. Darling documents a Wayland path that depends on compositor support and a global menu registrar. System controls bring their own service dependencies. [Darling’s AppKit backend work](https://github.com/darlinghq/darling/issues/937) |
| Apple WindowServer | Track the original binary as a separate research goal. Finder and Dock can drive implementation of the SkyLight behavior they need while Linux owns the display. The compatibility surface can grow to cover window ordering, input, shared surfaces, and compositing. [Apple Quartz Window Services](https://developer.apple.com/documentation/coregraphics/quartz-window-services), [ravynOS WindowServer roadmap](https://wiki.ravynos.com/roadmap) |

## First experiment

1. **Pin one Intel Big Sur build and one current Darling commit.** Use x86-64 Linux and a nested X11 session for the first pass. X11 provides standard mechanisms for listing, activating, and managing windows. Record the exact macOS build, CPU slice, Darling commit, and graphics backend for each run. [Extended Window Manager Hints](https://specifications.freedesktop.org/wm/latest/)
2. **Measure where Apple Finder stops.** Run a small AppKit app to validate the display path. Inventory the original Finder’s Mach-O dependencies and capture loader and crash logs from its launch. Big Sur put system libraries in the `dyld` shared cache. Compare stock Darling with the upstream cache approach if it is available for the selected build. Capture the first reproducible failure and identify whether it occurs during library loading, framework initialization, session service lookup, or rendering. [Apple’s Big Sur release notes](https://developer.apple.com/documentation/macos-release-notes/macos-big-sur-11_0_1-release-notes/), [Darling’s shared-cache experiment](https://blog.darlinghq.org/2026/12/03/steam-webkit-and-the-road-to-mac-os-9/)
3. **Use an interactive folder as the milestone.** Finder should open a local folder, render its contents, handle pointer and keyboard input, and repeat the workflow after relaunch. That result would justify a Dock experiment. A reproducible failure still identifies where compatibility work should start.

## Distribution and verification

Apple’s Big Sur license restricts use on non-Apple-branded computers and redistribution of Apple components. Keep Apple binaries and caches out of the public repository. Review the terms that apply to the test setup before adopting a user-supplied-media model. [Apple’s Big Sur software license](https://www.apple.com/legal/sla/docs/macOSBigSur.pdf)

This assessment is based on public sources. I did not run the Big Sur binaries. The Intel and X11 baseline is a proposed test configuration, and Finder’s first runtime blocker remains unknown.
