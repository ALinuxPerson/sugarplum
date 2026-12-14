# aqua4darling handoff

> Keep this file concise and current—update it in place rather than appending a chronological log. Checkpoints from December 11 onward are in [checkpoints.md](docs/archive/checkpoints.md), and December 10 laptop bring-up (checkpoints 1–32) is in [debian13-laptop.md](docs/archive/debian13-laptop.md).

## Where to resume

Follow [ROADMAP.md](ROADMAP.md) for priorities and acceptance tests.

**Current state.**
- **Controls & Finder:** All four startup controls (`calculator`, `paired`, `layout-de`, `direct`) and `finder-browse` pass on both `winit` and `drm` (`A4D_HARNESS_BACKEND=drm just vm-test <mode>`). SDDM `aqua4darling` session login/logout works ([Checkpoint 67](docs/archive/checkpoints.md#owned-display-stack-on-the-debian-13-vm)).
- **Menus & Dock:** Menu actions and focus restoration work across Finder, TextEdit, and Calculator ([Checkpoint 69](docs/archive/checkpoints.md#menu-commands-and-close-on-drm)). Checkpoint 86 ([checkpoints.md](docs/archive/checkpoints.md#dock-tiles-persistent-launch-and-reactivation-on-drm)) fixed duplicate Dock tiles and stale indicators (`just vm-test icons`) and verified Milestone 6 end-to-end (`just vm-test dock-launch`: persistent Calculator tile click-to-launch, Finder focus with Dock overlay, Dock reactivation of the same Calculator instance, menu ownership, and `2 + 3 = 5` keyboard input).
- **Apple `launchservicesd` & `IconServices`:** Apple's `launchservicesd` is the default across `just vm-stage`, `just vm-test`, and SDDM ([Checkpoint 84](docs/archive/checkpoints.md#promoting-apples-launchservicesd)); the Rust `launchservicesd` fallback has been removed ([Checkpoint 85](docs/archive/checkpoints.md#removing-the-rust-launchservicesd-fallback)). TextEdit and Calculator icons render in the isolated DB copy ([Checkpoint 83](docs/archive/checkpoints.md#big-sur-iconservices-on-drm)).
- **Desktop:** [Checkpoint 87](docs/archive/checkpoints.md#desktop-login-and-restart-on-drm) and [Checkpoint 88](docs/archive/checkpoints.md#calculator-exit-notifications-same-login-relaunch-and-skylight-shared-backing-fix-on-drm) passed two consecutive SDDM login, Finder/Dock/Calculator/TextEdit workflow, same-login Calculator quit (zero stale LaunchServices entries via RunningBoard exit notifications) and Dock relaunch (`2 + 3 = 5`), and logout cycles with `just vm-test desktop-session`, alongside `dock-launch` and `drm` `paired` controls. Host thermal state was nominal and stock `dyld` mtime was unchanged. Latest evidence under `logs/vm/debian13-vm/desktop-relaunch-20261213/` (runs ending `201253.KLFlXj` and `201530.QMtt9g`).
- **SystemUIServer:** [Checkpoint 91](docs/archive/checkpoints.md#eject-and-time-machine-together-on-drm) verified Eject and Time Machine together in the opt-in DRM session. `just vm-test systemuiserver` now tests both by default. Use `A4D_HARNESS_MENU_EXTRA=eject` or `timemachine` for one. Ordinary login still starts Finder and Dock. Evidence in `logs/vm/debian13-vm/extras-20261214/` (`080855.Vv2T6Z`, nominal thermals, unchanged stock dyld).
- **Apple WindowServer spike (#41):** Stopped; keep Rust `SkyLight` + `a4d-windowserver`. The code and run details stay unmerged on [`spike/apple-windowserver`](https://github.com/ALinuxPerson/aqua4darling/tree/spike/apple-windowserver). See the [decision](ROADMAP.md#apple-windowserver-spike).
- **Shared status items (#42)** — [Checkpoint 93](docs/archive/checkpoints.md#shared-status-items-on-drm) verified Eject, Time Machine, Clock, Control Center and Wi-Fi together in `just vm-test controlcenter`. Both panels open below the menu bar while Finder stays active. Click the same icon again to close a panel. The clock follows the VM’s time zone. Use the [Finder variant](harness/shims/build-finder-compat.sh) of `libsystem_eligibility.dylib` in `prefix-apple-desktop`. Evidence in `logs/vm/debian13-vm/status-20261214/` (nominal thermals, unchanged stock dyld).
- **Window registry and placement (#40)** — Building on [Checkpoint 94](docs/archive/checkpoints.md#global-window-ids-on-drm), WindowServer answers cross-process metadata queries and returns accepted move and resize bounds. All 35 WindowServer tests passed on Debian, including the two-client metadata and placement check. In isolated DRM `paired`, TextEdit resized and closed, Calculator displayed `5` after focus returned, and both apps started on the first attempt. Host thermals were nominal, tty1 was restored, and stock dyld mtime was unchanged. Evidence is under `logs/vm/debian13-vm/goal25-metadata-20261214/` (run `143256.ZktCWk`).
- **Shared Spaces (#40)** — [Checkpoint 95](docs/archive/checkpoints.md#shared-spaces-on-drm) moved the single-display Spaces model into WindowServer. All 47 WindowServer tests passed on Debian, including creation through one connection and listing through another. Isolated DRM `paired` passed with nominal thermals, tty1 restored and stock dyld mtime unchanged. Build and deploy matching SkyLight and WindowServer binaries together.
- **Shared Caps Lock (#40)** — [Checkpoint 96](docs/archive/checkpoints.md#shared-caps-lock-on-drm) verified that enabling Caps Lock in Calculator makes TextEdit type uppercase on DRM. The paired check also verified lowercase after toggling off and Calculator returning `5`. All 48 WindowServer tests passed. Host thermals were nominal, tty1 was restored and stock dyld mtime was unchanged. Evidence is under `logs/vm/debian13-vm/goal25-caps-20261214/`.
- **Shared keyboard modifiers (#40)** — [Checkpoint 97](docs/archive/checkpoints.md#held-keyboard-modifiers-across-apps) verified that right Shift held in Calculator still applies after clicking into TextEdit. TextEdit showed `AQUA` while Shift was held and `aqua text` after Shift and Caps Lock were cleared. Calculator returned `5`. All 49 WindowServer tests passed. Deploy matching SkyLight and WindowServer builds together.
- **Shared pointer and mouse state (#40)** — [Checkpoint 98](docs/archive/checkpoints.md#shared-pointer-and-mouse-state-on-drm) moved pointer queries, mouse button state, click counts and event timestamps into WindowServer. The two-client test saw the same position and buttons even with no window under the pointer. Both DRM `paired` and DRM `direct` typed, resized and closed TextEdit and returned to Calculator for `2 + 3 = 5`. Deploy matching SkyLight and WindowServer builds together.
- **Shared display configuration and Dock bounds (#40)** — [Checkpoint 99](docs/archive/checkpoints.md#shared-display-configuration-and-dock-bounds-on-drm) verified server-reported display geometry and visible Dock bounds. All 52 WindowServer tests, all four DRM controls, `finder-browse` and `dock-launch` passed. Deploy matching SkyLight and WindowServer builds together.
- **Goal 25 verified (#40)** — [Checkpoint 100](docs/archive/checkpoints.md#darwin-process-identity-and-goal-25-acceptance) resolved the Darwin test failure (#43). All 42 Darwin tests pass, and the rebuilt SkyLight passed the DRM paired control. The earlier VM and WindowServer results above cover the remaining [Goal 25 criteria](docs/roadmap-backlog.md#25-windowserver-owns-shared-state).
- **Goal 23 in progress (#5)** — Item 1, typed IPC messages, passed the four DRM controls and the app modes ([Checkpoint 101](docs/archive/checkpoints.md#typed-ipc-messages)). Phase 1 of the [Rust refactor plan](docs/rust-refactor-plan.md) (#46) split `a4d-base` into `sugarplum-models` and `sugarplum-protocol` and passed DRM `paired` and `dock-launch` ([Checkpoint 102](docs/archive/checkpoints.md#shared-models-and-protocol-crates)). Phase 2 moved every runtime path into one module under `/tmp/sugarplum/` and passed DRM `paired`, `dock`, `finder-browse` and `desktop-session` ([Checkpoint 103](docs/archive/checkpoints.md#runtime-paths-module)); deploy matching SkyLight and WindowServer builds together. Phase 3 moved log files to `tracing-appender` and the compositor to `clap` and `anyhow`, so unknown or malformed arguments are now errors. It passed DRM `paired` and winit `layout-de` ([Checkpoint 104](docs/archive/checkpoints.md#compositor-logging-and-arguments)). Phase 4a moved every Darwin call into `a4d-sys`, and `a4d-skylight` now forbids `unsafe`. It passed DRM `paired`, `direct`, `layout-de`, `menus`, `dock-launch` and `systemuiserver` ([Checkpoint 105](docs/archive/checkpoints.md#darwin-bindings-and-unsafe-isolation)). Phase 4b (#50) linked CoreGraphics directly and kept AppKit and QuartzCore runtime lookup. After [Checkpoint 106](docs/archive/checkpoints.md#generated-framework-bindings), the expanded event, menu, observer and constant bindings passed DRM `paired`, `direct`, `layout-de`, `menus` and `systemuiserver` ([Checkpoint 107](docs/archive/checkpoints.md#appkit-events-and-run-loop-observers)). Next is phase 5 (#51), consolidating SkyLight state into one struct. The goal stays open until the user says it is finished.

**Environment variable names.** Runtime keys use `A4D_*` / `DARLING_*` per [ENVIRONMENT_VARIABLES.md](docs/ENVIRONMENT_VARIABLES.md). A repo-root `.env` must define `DARLING_DSMOS_KEY`.

| Item | Pinned value or status |
| --- | --- |
| Runtime host | Apple Silicon-hosted Debian 13 x86_64 VM with KDE Wayland and `virgl (Apple M3)`. |
| Build host | Apple Silicon Mac, native arm64 Debian 13 container in OrbStack, cross-compiling to x86_64. |
| Darling | `24865bfc2675469af58f894c72dc68db4a6c2bd1` plus [patches/darling/series](patches/darling/series). |
| Apple media | Big Sur 11.7.11 (`20G1443`), Intel x86_64 slice. |

## Active runtime workflow

- The SDDM desktop uses `~/aqua4darling-work/prefix-apple-desktop`, seeded from the idle Dock launch control. Native controls use `~/aqua4darling-work/bin/a4d-windowserver` and isolated prefix `~/aqua4darling-work/prefix-calculator-vm`.
- `just vm-stage` does not copy the compositor, and the default runner takes only SkyLight from `stage/apple-lsd`. Copy a rebuilt `a4d-windowserver` to `~/aqua4darling-work/bin/` before a VM run.
- Runtime logs and screenshots are kept locally in gitignored `logs/vm/` (and build logs in `logs/build/`).
- Keep the [verified cache selection](config/cache-allowlists/calculator-boundary-selection.txt), [patched dyld](patches/dyld/cache-probe-verified.patch), [overlays](overlays/build-compat-overlays.sh), and Apple UI and ICU/ATS resources together in the isolated runtime setup.
- Install `iokitd` built with the [IOSurfaceRoot patch](patches/darling/src/external/iokitd/0001-iosurfaceroot-keep-service-send-right.patch) as `usr/sbin/iokitd` in the isolated prefix; keep stock `/usr/local/libexec/darling` unchanged.

## Common commands

Run `just` from the repository root for the [recipe list](Justfile):
- `just check` — runs `cargo fmt --check`, `cargo clippy`, `cargo test` for macOS crates, and Markdown link checks.
- `just build-windowserver` — cross-compiles `a4d-windowserver` to `dist/windowserver/a4d-windowserver`.
- `just build-darling` — cross-builds Darling via `scripts/cross-build-darling.sh`.
- `just build-overlays` — builds Mach-O overlays into `dist/overlays/` via `overlays/build-compat-overlays.sh`.
- `just extract-media --media InstallAssistant.pkg` — extracts Big Sur `20G1443` media into `media/20G1443/`.
- `just vm-stage` — stages harness scripts and `apple-lsd` artifacts onto the Debian VM.
- `just vm-test [mode]` — runs VM verification (`paired`, `calculator`, `layout-de`, `direct`, `finder-browse`, `menus`, `dock`, `icons`, `dock-launch`, `desktop-session`, `sddm-session`, `systemuiserver`, `controlcenter`, `suite`, etc.).

## Build and packaging

- Darling cross-build archive (`dist/darling-24865bfc2675-x86_64-debian13.tar.zst`, ~135 MB, 41,992 entries rooted at `usr/local`, sha256 `f054f42bc6ee233a653647f116339563aeac42d6ad58991ab78bc913f609a13c`) uses `scripts/cross-build-darling.sh`, `scripts/container/`, and `patches/darling/series`.
- OrbStack keeps source, build state, and ccache in `aqua4darling-src`, `aqua4darling-build`, and `aqua4darling-ccache`.

## Extracted Big Sur media

- `InstallAssistant.pkg` is the Apple-signed Big Sur 11.7.11 (`20G1443`) installer.
- `media/20G1443/` holds the 2.45 GB Intel dyld shared cache and complete bundles for Calculator, TextEdit, Finder, Dock, SystemUIServer, ControlCenter, and WindowServer. Keep all Apple files local and gitignored.
