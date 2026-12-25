# Sugarplum roadmap

**Goal** — Run unmodified Intel Big Sur 11.7.11 (`20G1443`) apps and desktop shell on Debian 13 x86_64 through Darling and Apple's frameworks. A user should be able to browse a folder in Finder, launch Calculator from the Dock, switch to TextEdit and back, and use the focused app's menus in one native Wayland session.

**Stage** — Prototype, unversioned. The [release stages](#release-stages) define alpha, beta and 1.0.

**Startup status** — [Checkpoint 48](docs/archive/checkpoints.md#startup-timing-on-the-debian-13-vm) passed the original 22 controls without retries. **Finder** — [Checkpoint 61](docs/archive/checkpoints.md#finder-registration-and-first-desktop-frame) browsed a folder and relaunched cleanly. **Display stack** — [checkpoint 65](docs/archive/checkpoints.md#owned-display-stack-on-the-debian-13-vm) passed the controls and Finder on [DRM/KMS](#owned-display-stack), and checkpoint 67 logged in to the Sugarplum SDDM session. **Menus** — [checkpoint 69](docs/archive/checkpoints.md#menu-commands-and-close-on-drm) verified menu actions in all three apps and focus restoration after closing TextEdit. **Dock** — [checkpoint 86](docs/archive/checkpoints.md#dock-tiles-persistent-launch-and-reactivation-on-drm) fixed duplicate tiles and stale indicators, layers Dock above Desktop and Normal windows, launches Calculator from its persistent tile via RunningBoard, and reactivates the same running instance after Finder takes focus (`2 + 3 = 5` without clicking Calculator's window). **Desktop** — [Checkpoint 87](docs/archive/checkpoints.md#desktop-login-and-restart-on-drm) passed two full SDDM logins with Finder and Dock, app switching and logout, and [Checkpoint 88](docs/archive/checkpoints.md#calculator-exit-notifications-same-login-relaunch-and-skylight-shared-backing-fix-on-drm) verified RunningBoard exit delivery, zero stale Calculator registrations after quit, and same-login Dock relaunch (`2 + 3 = 5`) on DRM. [Checkpoint 91](docs/archive/checkpoints.md#eject-and-time-machine-together-on-drm) verified Eject and Time Machine together in the opt-in session. [Checkpoint 93](docs/archive/checkpoints.md#shared-status-items-on-drm) verified five status items across two processes and both ControlCenter panels. **Shared state** — [Goal 25 passed](docs/archive/checkpoints.md#darwin-process-identity-and-goal-25-acceptance). **Idiomatic Rust** — [Goal 23 passed](docs/archive/checkpoints.md#typed-input-and-skylight-ffi) and the owner signed it off.

This file owns priorities and completion criteria. [HANDOFF.md](HANDOFF.md) owns the VM setup, commands and dated evidence. The [feasibility analysis](docs/analysis/ANALYSIS.md) explains the original design choices. Update the status here when a checkpoint demonstrates the corresponding result.

## Milestones

| Order | Status | What counts as done |
| --- | --- | --- |
| 1. Apple apps on Wayland | Verified on the configured VM | [Calculator](docs/archive/checkpoints.md#big-sur-calculator-on-the-debian-13-vm) displays `5` after `2 + 3 =`. [TextEdit and Calculator](docs/archive/checkpoints.md#native-event-port-and-launchservices-notifications-on-the-debian-13-vm) share a compositor, accept input and switch menu bars with focus. |
| 2. Reliable startup | Verified on the configured VM | Both controls pass repeatedly on the first launch. Every failed attempt leaves enough evidence to classify it. See the [acceptance test](#reliable-startup). |
| 3. Finder | [Verified on the configured VM](docs/archive/checkpoints.md#finder-registration-and-first-desktop-frame) | Open a local folder, show its actual contents, select with the pointer, navigate with the keyboard, quit and repeat after relaunch. |
| 4. Owned display stack | [Verified on the configured VM](docs/archive/checkpoints.md#owned-display-stack-on-the-debian-13-vm). With KDE logged in, logout returns to KDE; return to the greeter with no other session is untested | `sugarplum-windowserver` drives the VM's virtio-gpu through DRM/KMS and reads input through libinput on its own VT under seatd, while KDE stays logged in on its own VT. It draws its own cursor and saves screenshots from its own frame. All startup controls and `finder-browse` pass on this backend without KDE shortcut blocking, window maximizing or Spectacle. SDDM lists a Sugarplum session that starts the windowserver and returns to the greeter on logout. See the [plan](#owned-display-stack). |
| 5. Menus across apps | [Verified on the configured VM](docs/archive/checkpoints.md#menu-commands-and-close-on-drm) | Switch among Finder, TextEdit and Calculator. Open a menu and invoke an observable action in each. Closing the focused window restores the correct owner and input target. |
| 6. Dock | [Verified on the configured VM](docs/archive/checkpoints.md#dock-tiles-persistent-launch-and-reactivation-on-drm) | Apple's Dock renders, launches Calculator, then reactivates the same running instance after focus moves to Finder. Verify window stacking, keyboard focus and menu ownership together. |
| 7. Desktop session | Verified on the configured VM. [Login and relaunch](docs/archive/checkpoints.md#calculator-exit-notifications-same-login-relaunch-and-skylight-shared-backing-fix-on-drm) and [shared status items](docs/archive/checkpoints.md#shared-status-items-on-drm) passed. | Start Finder and Dock together from a fresh session, complete the goal above, quit and restart cleanly. Then add SystemUIServer menu extras one at a time, implement multi-item placement, and evaluate ControlCenter last. |

The server is [Smithay](crates/windowserver/), with a DRM/KMS backend and a nested winit backend on KDE Wayland. Our own SkyLight, now a [pinned build](scripts/build-legacy-skylight.sh), sends window updates over a Unix socket with shared-memory pixels; [goal 27](docs/roadmap-backlog.md#27-apples-skylight-as-the-client) moves the apps to Apple's SkyLight one at a time; Calculator, TextEdit, Finder and Dock have moved, and SystemUIServer and ControlCenter are left. Apple's `launchservicesd` tracks application state. Use DRM/KMS for desktop milestones to avoid interference from KDE shortcuts, window management and the host cursor. Keep nested winit for development. Apple's WindowServer (apart from the [spike](#apple-windowserver-spike)), X11/Xephyr, Spaces and Mission Control are outside the first session target. Linux apps, loginwindow, the boot screen and Tahoe are [later goals](#later-goals).

## Apple WindowServer spike

A time-boxed experiment to find out whether running Apple's WindowServer on fake IOKit services is practical, before more work goes into what it would replace. It ran before the ControlCenter evaluation and goal 25. SkyLight stays the main path.

1. **Inventory (2–3 days).** Run it in an isolated prefix and record what it asks for. Stop if it needs a Metal GPU or the list is unmanageable.
2. **First frame (about a week).** Only if step 1 looks manageable, fake enough to show one image.

**Decision (stop):** Keep Rust `SkyLight` + `sugarplum-windowserver`. Apple's `WindowServer -virtualonly` ran its software compositor with no Metal device and placed a second process's window, with its shadow, on a virtual display. The window was plain white: none of the client's drawing arrived, so the first-frame step is only partly met. Real apps would still need cross-process `IOSurface` and window pixels, DRM/KMS scanout, input, a login session and missing Darling kernel features. Compositing speed was not recorded. The work stays on [`spike/apple-windowserver`](https://github.com/ALinuxPerson/sugarplum/tree/spike/apple-windowserver). See the [plan](docs/roadmap-backlog.md#apple-windowserver-spike). [Goal 27](docs/roadmap-backlog.md#27-apples-skylight-as-the-client) keeps this server and later replaces the Rust client with Apple's SkyLight.

## Later goals

Most of these extend the desktop session after milestone 7, and the table says when each can start. Each is possible, but they differ in cost and risk. The newer macOS releases come last, once the rest of the code has matured, with macOS 27 on ARM64 at the very end.

| Order | Goal | Start after | Cost and main risk |
| --- | --- | --- | --- |
| 25. | [WindowServer owns shared state](docs/roadmap-backlog.md#25-windowserver-owns-shared-state) | 7 and the [spike](#apple-windowserver-spike) | Medium to large. Mostly our own code. SkyLight's synchronous queries need replies over a one-way protocol. |
| 26. | [XPC shared memory in Darling](docs/roadmap-backlog.md#26-xpc-shared-memory-in-darling) | 7 | Medium. A Darling patch to libxpc on top of darlingserver's memory entries, offered upstream. The risk is in Darling's Mach VM, and every patch makes a rebase dearer. |
| 23. | [Idiomatic Rust](docs/roadmap-backlog.md#23-idiomatic-rust) | 25 | Medium. Mostly our own code. A refactor can change behavior at the IPC or ABI boundary. |
| 27. | [Apple's SkyLight as the client](docs/roadmap-backlog.md#27-apples-skylight-as-the-client) | 25 and 23 | Large. Our server learns Big Sur's Mach messages and our own SkyLight goes: its source is removed, and the runners not moved yet use a pinned build. The risks are the size of the message table and shared memory the client maps from the server. |
| 28. | [Apple's render server behind WindowServer](docs/roadmap-backlog.md#28-apples-render-server-behind-windowserver) | 27, and 26 for shared memory | Large. Hosts QuartzCore's render server in Darling. Cross-process `IOSurface` is the blocker the spike hit. |
| 29. | [Split into repositories under SugarplumProject](docs/roadmap-backlog.md#29-split-into-repositories-under-sugarplumproject) | 27 | Medium. No new behavior. Changes that cross repositories need linked commits and a new pin. |
| 30. | [Protocol reference and internals notes as books](docs/roadmap-backlog.md#30-protocol-reference-and-internals-notes-as-books) | 29 | Small. Mostly editing, for readers new to the project. |
| 31. | [The test harness as a Python library](docs/roadmap-backlog.md#31-the-test-harness-as-a-python-library) | 27 | Large. Our own code, moved one test mode at a time. A rewritten check can pass without testing anything. |
| 8. | [Retina scaling](docs/roadmap-backlog.md#8-retina-scaling) | Stage 1 now, stage 2 after 5 | Small, then medium. Every place that mixes points and pixels. |
| 9. | [Mac cursors](docs/roadmap-backlog.md#9-mac-cursors) | 5, alongside Retina stage 2 | Small to medium. Tracing AppKit's cursor calls. |
| 10. | [loginwindow runs the session](docs/roadmap-backlog.md#10-loginwindow-runs-the-session) | 7 | Medium. Unknown set of private services. |
| 11. | [Linux apps beside Mac apps](docs/roadmap-backlog.md#11-linux-apps-beside-mac-apps) | 6 | Large. Mostly our own code, so the risk is low. |
| 12. | [Notifications](docs/roadmap-backlog.md#12-notifications) | 7, and 11 for Linux apps | Medium. NotificationCenter is largely SwiftUI. |
| 13. | [Linux tray icons in the menu bar](docs/roadmap-backlog.md#13-linux-tray-icons-in-the-menu-bar) | 7 and 11 | Medium. Mostly our own code. |
| 14. | [Settings and menu extras control Linux](docs/roadmap-backlog.md#14-settings-and-menu-extras-control-linux) | 7 | Large, but each setting is separate. Bluetooth is the hardest. |
| 15. | [Finder and Linux share files and apps](docs/roadmap-backlog.md#15-finder-and-linux-share-files-and-apps) | 7, and 11 for Linux apps | Large. Mostly our own code, in LaunchServices shims and bridges. |
| 24. | [Custom icons and appearance](docs/roadmap-backlog.md#24-custom-icons-and-appearance) | 7, and 14 for the settings pane | Medium. Icon caching, and telling running apps about changes. |
| 16. | [loginwindow is the login screen](docs/roadmap-backlog.md#16-loginwindow-is-the-login-screen) | 10 | Large. Authorization and directory services, security, and isolating users from each other. |
| 17. | [Apple boot screen](docs/roadmap-backlog.md#17-apple-boot-screen) | 16 | Small. Recreated on Linux, not run. |
| 18. | [Install from your own macOS media](docs/roadmap-backlog.md#18-install-from-your-own-macos-media) | 7 for a first version | Medium. Packaging and a clean-machine test. |
| 22. | [Mirabelle live image](docs/roadmap-backlog.md#22-mirabelle-live-image) | 11 and 18 | Medium to large. Image building, the setup app and installing to disk safely. |
| 19. | [GPU acceleration](docs/roadmap-backlog.md#19-gpu-acceleration) | 7, or sooner if a [trigger](docs/roadmap-backlog.md#19-gpu-acceleration) appears | Large, in stages. Metal is the hardest. |
| 20. | [Newer macOS, one release at a time, up to Tahoe](docs/roadmap-backlog.md#20-newer-macos-one-release-at-a-time-up-to-tahoe) | 8–19 mature | Very large, split into five steps. The loader first, then SkyLight at every step, then Liquid Glass. |
| 21. | [macOS 27 Golden Gate on ARM64](docs/roadmap-backlog.md#21-macos-27-golden-gate-on-arm64) | 20 | Very large. A second architecture: an ARM64 Darling, arm64e Apple binaries and ARM64 Linux hardware. |


See [roadmap-backlog.md](docs/roadmap-backlog.md) for detailed plans for goals 8–31, Apple's bundled app tiers, and post-1.0 maintenance.

## Release stages

The project follows [Semantic Versioning](https://semver.org/). 1.0 is a usable desktop on one macOS release, not the end of the roadmap. The macOS upgrades and the ARM64 port come after it.

| Stage | Versions | What may change |
| --- | --- | --- |
| Prototype (now) | Unversioned, or `0.0.x` | Anything. Only the developers use it. |
| Alpha | `0.1.0`, `0.2.0`, … | Anything, between minor versions. Each alpha adds goals. |
| Beta | `1.0.0-beta.1`, `1.0.0-beta.2`, … | Only fixes. Features and the public interface are frozen for 1.0. |
| Release candidate | `1.0.0-rc.1`, … | Only fixes for release blockers. |
| Release | `1.0.0` | The public interface is stable from here on. |

### Public interface

SemVer versions the public interface, so it is defined here:

- **Public:** the setup and uninstall commands and their options, the configuration file format, the documented environment variables that users set, the user data layout that upgrades must keep, the session names registered with the display manager, and the supported platforms (Debian release, macOS release and architecture).
- **Internal:** the SkyLight-to-windowserver IPC, the crate APIs and the harness. All components ship together, so these can change in any release.

### Alpha (`0.1.0`)

The first version someone else can install and try:

- Milestones 1–7: the complete Big Sur desktop session.
- [Retina scaling](docs/roadmap-backlog.md#8-retina-scaling) stage 1, so the UI is the right size on HiDPI screens.
- A first version of the [installer](docs/roadmap-backlog.md#18-install-from-your-own-macos-media). Nobody else can try the project without it, and it is how the project avoids distributing Apple files.
- A way to collect logs for bug reports, and a list of known issues.
- Tested on the development VM and at least one real machine.
- Trademark clearance for [Sugarplum and Mirabelle](docs/roadmap-backlog.md#names-and-releases) before a public release.

Later alpha versions each add goals until the 1.0 scope is reached.

### Beta (`1.0.0-beta.1`)

**1.0 scope:** goals 8–16, 18, 22, 23, 25 and 26, everything that makes it a daily desktop, including the login screen. The boot screen (17), GPU acceleration (19, unless speed demands it), the macOS upgrades (20 and 21) and custom icons and appearance (24) come after 1.0.

To enter beta:

- Every 1.0 goal passes its **Done** test, and every [tier 1 and tier 2 app](docs/roadmap-backlog.md#apples-bundled-apps) passes its check.
- The public interface is frozen. Upgrading from one beta to the next keeps user data.
- Regression tests run automatically on every merge.
- The login screen and greeter have had a security review, since they handle passwords.
- Tested on several real machines, including Intel and AMD graphics and a laptop with a battery.
- User documentation covers installing, upgrading and reporting bugs.

### Release candidate and 1.0.0

A release candidate has no known release blockers and passes `just vm-test suite` repeatedly. Then it soaks, for example through a few weeks of daily use by the developers, without a new blocker. 1.0.0 is the last release candidate, unchanged.

### After 1.0

| Version bump | When |
| --- | --- |
| Patch (`1.0.1`) | Bug fixes, and support for a macOS point update. |
| Minor (`1.1.0`) | New goals such as GPU acceleration or the boot screen, new tier 2 apps, new Linux distributions. |
| Major (`2.0.0`) | Dropping or replacing a supported macOS release, an incompatible change to the configuration or commands, or dropping a Debian release. |

Each step of [goal 20](docs/roadmap-backlog.md#20-newer-macos-one-release-at-a-time-up-to-tahoe) drops the previous macOS release, so each step is a major version. On the ARM64 line that means about one major version a year, following Apple's release cycle.


## Reliable startup

[Checkpoint 47](docs/archive/checkpoints.md#private-shared-cache-reservation-on-the-debian-13-vm) verified the loader patch with 500 cache starts. [Checkpoint 48](docs/archive/checkpoints.md#startup-timing-on-the-debian-13-vm) showed that the `326×215` frame precedes the full keypad during normal startup. Keep the `232×321` frame and arithmetic checks.

To accept startup reliability, run `just vm-test suite` after staging ([not a routine regression check](AGENTS.md#vm-test-constraints)). Require ten consecutive standalone and ten paired native passes, then one German layout pass on the same build, all without retries. Inspect the screenshots and stock dyld mtimes. The [runner](harness/tests/sugarplum-vm-native-events.sh) captures slow launches at 12 seconds and uses [host thermal readings](harness/README.md) to extend the startup deadline. For failures compare the attempt’s app, SkyLight and compositor logs, screenshot and any live thread sample before changing the runtime.

### Regression checks

On the [configured VM](HANDOFF.md#active-runtime-workflow), run `just vm-test` for the native pair. It builds and copies whatever is out of date first ([how](harness/README.md#current-binaries)). Use `just vm-test calculator` or `just vm-test layout-de` for individual controls with host telemetry.

| Runner setting | Inspect the result |
| --- | --- |
| `MODE=calculator` | Full keypad, Calculator menu and 5 (`dist/logs/debian13-vm/mldr-region-calculator-20261211.png`) |
| Default native pair | Type in TextEdit, resize and close it, then return to Calculator and get 5 (`dist/logs/debian13-vm/mldr-region-paired-calculator-return-20261211.png`). |
| `MODE=layout-de` | TextEdit shows German key mapping (`dist/logs/debian13-vm/mldr-region-layout-de-typed-20261211.png`), including `qwertz y"`. The run fails unless TextEdit sent WindowServer a German layout and shows that text. |

Keep the controls green at every milestone. Follow [AGENTS.md](AGENTS.md) for build checks, isolation and cleanup. Compare stock dyld mtime before and after every run. Save logs and screenshots in VM evidence and link them from the handoff. Keep Apple media local.

## Finder first experiment

The [extracted bundles](HANDOFF.md#extracted-big-sur-media) include Finder and Dock. Extraction establishes availability only. [Two consecutive `just vm-test finder-browse` runs](docs/archive/checkpoints.md#finder-registration-and-first-desktop-frame) browsed FinderTest, selected with the pointer and keyboard and quit cleanly. Placeholder text-file icons, duplicate iCloud Drive sidebar entries and the `/Volumes/SystemRoot/tmp` crash remain deferred. Keep `finder-browse` passing as later milestones add Finder.

1. Create a disposable local folder with known filenames and a subfolder. Use a separate test prefix based on the working configuration. Preserve the [Calculator image list](config/cache-allowlists/calculator-boundary-selection.txt) and record Finder additions separately.
2. Launch Finder under a timeout. Record the last successful stage and first blocking dependency, from image loading through service registration, window creation, first visible contents and input. Save a trace or thread sample on failure.
3. Address one demonstrated dependency at a time. Verify private call signatures against the pinned cache, rerun Finder and the controls, then test relaunch. Defer desktop icons, search, cloud services and previews until a local folder works.

## Owned display stack

The VM has one virtio-gpu card (`card0`, `renderD128`, virgl) whose preferred mode follows the QEMU SDL window, 3420×2148 on December 12. KDE holds DRM master on its own VT through SDDM (tty2 with auto login, tty1 after a login at the greeter, which then has a VT of its own); the harness finds it at run time. The windowserver takes the free vt8 instead, so the KDE session survives every run.

1. Install seatd on the VM. First check that a VT round trip without our compositor gives KDE its output and input back. [Checkpoint 63](docs/archive/checkpoints.md#owned-display-stack-on-the-debian-13-vm) did this for vt2 and vt8. The runner must restore KDE's VT on every exit path, including timeouts.
2. Add `--backend drm` beside winit: a libseat session, udev device discovery, GBM and EGL with the existing GLES renderer on virgl, and Pixman on dumb buffers if EGL on GBM fails. Steps 2–4 are implemented, and checkpoint 64 found EGL on GBM working, so the Pixman fallback is not built. Use the connector's preferred mode and draw the 1280×800 desktop at the largest integer scale that fits, centered. Stop rendering while the session is paused.
3. Read input through libinput: the existing keyboard layout selection, relative and absolute pointers clamped to the desktop, a software cursor and VT switch keys. The uinput helpers and the QEMU tablet reach the compositor directly.
4. Write a PNG of the composed frame on request through the compositor's IPC, replacing Spectacle.
5. Select the backend in the native and Finder runners. On DRM skip the KDE maximize, shortcut blocking and Spectacle steps. Accept the milestone with all startup controls and `finder-browse`. Checkpoint 65 passed them on the DRM backend (`SUGARPLUM_HARNESS_BACKEND=drm`).
6. Register a Sugarplum session with SDDM: a `/usr/local/share/wayland-sessions/` entry and a launcher that starts the windowserver on the DRM backend with `LIBSEAT_BACKEND=logind`, since seatd also runs on the VM. `ReuseSession=false` lets alp log in while KDE stays logged in. Checkpoint 67 verified login from the greeter, a launched Calculator, and logout (`just vm-test sddm-session`). Automated tests keep using the separate VT. [Checkpoint 87](docs/archive/checkpoints.md#desktop-login-and-restart-on-drm) extended the launcher to start Finder and Dock. Run `just vm-test desktop-session` to exercise two logins on the same prefix.

## Supporting work and when to prioritize it

| Trigger | Work |
| --- | --- |
| Rebuilding on a clean VM | Document or restore the missing staged input helpers and probe build steps. Verify the [startup metadata workaround](docs/archive/checkpoints.md#paired-startup-lock-cycle-on-the-debian-13-vm) and [patched iokitd](docs/archive/checkpoints.md#iosurfaceroot-service-wait-on-the-debian-13-vm) in a fresh prefix. Track removal of the probe separately. |
| Loader hardening or another reservation failure | Report exhausted retries. Evaluate retaining the reservation from `mldr` through dyld takeover using the [loader notes](docs/archive/checkpoints.md#loader-follow-up). Repeat the 500-start stress test and all startup controls. |
| Slow startup or incorrect app state | Time [command 110](docs/archive/checkpoints.md#launchservices-command-110-on-the-debian-13-vm) before implementing Darling XPC shared memory and a live session page ([goal 26](docs/roadmap-backlog.md#26-xpc-shared-memory-in-darling)). Trace commands 200, 320, 370, 450 and 520 when a client needs their real replies. |
| A control stops in an input helper | [Checkpoint 62](docs/archive/checkpoints.md#input-helpers-in-the-repository) moved both helpers into the repository with an absolute pointer, bounded teardown and a slow-exit record. If `INPUT_HELPER_SLOW_EXIT` appears, classify the hang from the helper's timestamps. If a press lands wrong, compare the calibration line with the compositor log before changing an app. |
| Missing interaction or stalled drawing | Add wheel events for scrolling, investigate activation when focus tests fail, and sample the process-wide render lock on a stall. Require evidence of a cross-process rendering need before expanding beyond software readback. |
