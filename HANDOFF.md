# aqua4darling handoff

> Keep this file concise and current—update it in place rather than appending a chronological log. Historical checkpoints (33–91) are archived in [checkpoints.md](docs/archive/checkpoints.md), and December 10 laptop bring-up (checkpoints 1–32) is in [debian13-laptop.md](docs/archive/debian13-laptop.md).

## Where to resume

**Branch scope** — On `spike/apple-windowserver`, work exclusively on the [Apple WindowServer spike](ROADMAP.md#apple-windowserver-spike) (#41). Defer all other roadmap goals to other branches.

**Current state.**
- **Controls & Finder:** All four startup controls (`calculator`, `paired`, `layout-de`, `direct`) and `finder-browse` pass on both `winit` and `drm` (`A4D_HARNESS_BACKEND=drm just vm-test <mode>`). SDDM `aqua4darling` session login/logout works ([Checkpoint 67](docs/archive/checkpoints.md#owned-display-stack-on-the-debian-13-vm)).
- **Menus & Dock:** Menu actions and focus restoration work across Finder, TextEdit, and Calculator ([Checkpoint 69](docs/archive/checkpoints.md#menu-commands-and-close-on-drm)). Checkpoint 86 ([checkpoints.md](docs/archive/checkpoints.md#dock-tiles-persistent-launch-and-reactivation-on-drm)) fixed duplicate Dock tiles and stale indicators (`just vm-test icons`) and verified Milestone 6 end-to-end (`just vm-test dock-launch`: persistent Calculator tile click-to-launch, Finder focus with Dock overlay, Dock reactivation of the same Calculator instance, menu ownership, and `2 + 3 = 5` keyboard input).
- **Apple `launchservicesd` & `IconServices`:** Apple's `launchservicesd` is the default across `just vm-stage`, `just vm-test`, and SDDM ([Checkpoint 84](docs/archive/checkpoints.md#promoting-apples-launchservicesd)); the Rust `launchservicesd` fallback has been removed ([Checkpoint 85](docs/archive/checkpoints.md#removing-the-rust-launchservicesd-fallback)). TextEdit and Calculator icons render in the isolated DB copy ([Checkpoint 83](docs/archive/checkpoints.md#big-sur-iconservices-on-drm)).
- **Desktop:** [Checkpoint 87](docs/archive/checkpoints.md#desktop-login-and-restart-on-drm) and [Checkpoint 88](docs/archive/checkpoints.md#calculator-exit-notifications-same-login-relaunch-and-skylight-shared-backing-fix-on-drm) passed two consecutive SDDM login, Finder/Dock/Calculator/TextEdit workflow, same-login Calculator quit (zero stale LaunchServices entries via RunningBoard exit notifications) and Dock relaunch (`2 + 3 = 5`), and logout cycles with `just vm-test desktop-session`, alongside `dock-launch` and `drm` `paired` controls. Host thermal state was nominal and stock `dyld` mtime was unchanged. Latest evidence under `logs/vm/debian13-vm/desktop-relaunch-20261213/` (runs ending `201253.KLFlXj` and `201530.QMtt9g`).
- **SystemUIServer:** [Checkpoint 91](docs/archive/checkpoints.md#eject-and-time-machine-together-on-drm) verified Eject and Time Machine together in the opt-in DRM session. `just vm-test systemuiserver` now tests both by default. Use `A4D_HARNESS_MENU_EXTRA=eject` or `timemachine` for one. Ordinary login still starts Finder and Dock. Evidence in `logs/vm/debian13-vm/extras-20261214/` (`080855.Vv2T6Z`, nominal thermals, unchanged stock dyld).
- **[Apple WindowServer spike](ROADMAP.md#apple-windowserver-spike) (#41) — Step 2 partly met (the client's drawing did not arrive; the window is white); decision: stop and keep Rust `SkyLight` + `a4d-windowserver`.** On `spike/apple-windowserver`, Big Sur `WindowServer -virtualonly` activated `CompositorSW` (`0` Metal devices) with an active `1280×1024` virtual display (`0x41dc9d00`), accepted a second-process Apple `SkyLight` client (`SLSNewWindow wid=7`, `SLWindowContextCreate`, `SLSFlushWindowContentRegion`), and composited `wid=7` (`320×200` at `(40,40)`, `64,000` `0xffffffff` pixels) with a real macOS drop shadow (`L008` `366×246`, `21,628` bytes) into a `1280×1024` BGRA surface (`85,628` non-zero pixels, visually verified via `iosurface-3-1280x1024-comp.ppm` in `logs/vm/debian13-vm/windowserver-20261214/apple-windowserver-AXApqy/`, `nominal` thermals, unchanged `stock dyld`).
- **Blockers established:** Requires cross-process `IOSurfaceRoot` (`0xd`, `0x0`–`0x3`, `0x23` Mach port transfer — `CGDisplayCreateImage` stalled at `0x23`), cross-process window pixel transfer (`wid=7` composited white; `CGWindowListCreateImage` timed out at `1000 ms` with no VBL tick), `IOFramebuffer`/DRM scanout, `IOHIDEventSystem`/libinput, `loginwindow`/entitlements (`com.apple.private.sessionmanager`), `tccd`, and Darling kernel gaps (`MPO_TG_BLOCK_TRACKING`, syscalls `530`/`499`, Mach traps `11`/`95`).
- **Reproduce Step 2 frame dump** — Build/stage with `harness/shims/build-windowserver-trace.sh` after `just vm-stage`, then run `A4D_HARNESS_WS_SKIP_HID_OPEN=1 A4D_HARNESS_WS_LIMIT_GPU_WAIT=1 A4D_HARNESS_WS_FAKE_WRANGLER=1 A4D_HARNESS_WS_LOG_OSLOG=1 A4D_HARNESS_WS_ALLOW_SESSION=1 A4D_HARNESS_WS_CREATE_SESSION=1 A4D_HARNESS_WS_STRIP_TG_TRACKING=1 A4D_HARNESS_WS_FAKE_IOSURFACE=1 A4D_HARNESS_WS_FIX_MK_TIMER=1 A4D_HARNESS_WS_DUMP_IOSURFACE=1 A4D_HARNESS_WS_CLIENT_PROBE=1 bash ~/aqua4darling-work/stage/aqua-vm-apple-windowserver.sh -virtualonly`.
- **Next** — Merge/return to main path, evaluate Apple's ControlCenter, then [Goal 25](docs/roadmap-backlog.md#25-windowserver-owns-shared-state).

**Environment variable names.** Runtime keys use `A4D_*` / `DARLING_*` per [ENVIRONMENT_VARIABLES.md](docs/ENVIRONMENT_VARIABLES.md). A repo-root `.env` must define `DARLING_DSMOS_KEY`.

| Item | Pinned value or status |
| --- | --- |
| Runtime host | Apple Silicon-hosted Debian 13 x86_64 VM with KDE Wayland and `virgl (Apple M3)`. |
| Build host | Apple Silicon Mac, native arm64 Debian 13 container in OrbStack, cross-compiling to x86_64. |
| Darling | `24865bfc2675469af58f894c72dc68db4a6c2bd1` plus [patches/darling/series](patches/darling/series). |
| Apple media | Big Sur 11.7.11 (`20G1443`), Intel x86_64 slice. |

## Active runtime workflow

- The SDDM desktop uses `~/aqua4darling-work/prefix-apple-desktop`, seeded from the idle Dock launch control. Native controls use `~/aqua4darling-work/bin/a4d-windowserver` and isolated prefix `~/aqua4darling-work/prefix-calculator-vm`.
- Runtime logs and screenshots are kept locally in gitignored `logs/vm/` (and build logs in `logs/build/`).
- Keep the [verified cache selection](config/cache-allowlists/calculator-boundary-selection.txt), [patched dyld](patches/dyld/cache-probe-verified.patch), [overlays](overlays/build-compat-overlays.sh), and Apple UI and ICU/ATS resources together in the isolated runtime setup.
- Install `iokitd` built with the [IOSurfaceRoot patch](patches/darling/src/external/iokitd/0001-iosurfaceroot-keep-service-send-right.patch) as `usr/sbin/iokitd` in the isolated prefix; keep stock `/usr/local/libexec/darling` unchanged.

## Common commands

Run `just` from the repository root for the [recipe list](Justfile):
- `just build-windowserver` — cross-compiles `a4d-windowserver` to `dist/windowserver/a4d-windowserver`.
- `just build-darling` — cross-builds Darling via `scripts/cross-build-darling.sh`.
- `just build-overlays` — builds Mach-O overlays into `dist/overlays/` via `overlays/build-compat-overlays.sh`.
- `just extract-media --media InstallAssistant.pkg` — extracts Big Sur `20G1443` media into `media/20G1443/`.
- `just vm-stage` — stages harness scripts and `apple-lsd` artifacts onto the Debian VM.
- `just vm-test [mode]` — runs VM verification (`paired`, `calculator`, `layout-de`, `direct`, `finder-browse`, `menus`, `dock`, `icons`, `dock-launch`, `desktop-session`, `sddm-session`, `suite`, etc.).

## Build and packaging

- Darling cross-build archive (`dist/darling-24865bfc2675-x86_64-debian13.tar.zst`, ~135 MB, 41,992 entries rooted at `usr/local`, sha256 `f054f42bc6ee233a653647f116339563aeac42d6ad58991ab78bc913f609a13c`) uses `scripts/cross-build-darling.sh`, `scripts/container/`, and `patches/darling/series`.
- OrbStack keeps source, build state, and ccache in `aqua4darling-src`, `aqua4darling-build`, and `aqua4darling-ccache`.

## Extracted Big Sur media

- `InstallAssistant.pkg` is the Apple-signed Big Sur 11.7.11 (`20G1443`) installer.
- `media/20G1443/` holds the 2.45 GB Intel dyld shared cache and complete bundles for Calculator, TextEdit, Finder, Dock, SystemUIServer, ControlCenter, and WindowServer. Keep all Apple files local and gitignored.
