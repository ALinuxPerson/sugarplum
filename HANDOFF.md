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
- **[Apple WindowServer spike](ROADMAP.md#apple-windowserver-spike) (#41)** — Inventory in progress on `spike/apple-windowserver`. [Build and stage](harness/shims/build-windowserver-trace.sh) the [probe](harness/tests/aqua-vm-apple-windowserver.sh) with Bash. The stock launcher exited 1 when Darling returned no cache directory. Supplying one exposed Apple sandbox initialization failure. Using Darling’s sandbox stubs in this copy reached `SLXServer`. Pass `-daemon` (runner default) to trace the server directly.
- **Spike evidence** — `logs/vm/debian13-vm/windowserver-20261214/`, nominal host thermals and unchanged stock dyld. Normal launch (`PrrfQe`) got an empty IOHIDSystem iterator and exited 1. With `-virtualonly` (`cb2kJh`), CARenderServer check-in and LaunchServices lookup succeeded. The main thread waited inside IOHIDSessionOpen and a CA render server thread existed. Syscall 530 is kqueue_workloop_ctl. Its role is unknown.
- **CoreDisplay** — Simulating HID open without input reached AppleGPUWrangler polling (`9W3H5T`). A bounded lookup returned null and CoreDisplay aborted (`biJw2q`). The type 0 client requested selector `0xa0000001` (`AdklI6`). Accepting the in-place version word `0x47570002` returned a handle and exposed GPUWranglerWaitForPublish (`5DKIp4`, selector `0xa0000004`, 8 input bytes). Simulated publish reached GPUWranglerRegisterEventBlock failure (`RHwKWn`).
- **Decision for #41** — Continue on this branch to the time-boxed first-frame experiment. With simulated static IOGeneralInterest registration (`XHOm8E` and `F47jv8`), the main thread reached `SLXServer → server_loop → CGXRunOneServicesPass` by the 10 s sample. CoreDisplay Mach server, VirtualDisplayListener and CA render threads were present. Both probes timed out at 30 s. No frame, working input or Metal requirement established.
- **Service inventory** — `F47jv8` confirmed check-in for `com.apple.windowserver`, `com.apple.windowserver.active`, `com.apple.VirtualDisplay`, CoreDisplay.master and CoreDisplay.Notification. Powerdxpc and ColorSync display service lookups returned `0x44e`. Mach trap 95 was unimplemented. Other observed matches included AppleGraphicsDeviceControl, AppleGraphicsControl, IOPlatformExpertDevice, IOResources, IOHIDDevice and IOAccelerator. Selector `0x20` used port 0.
- **Next** — Probe a virtual display from a second process using Apple's SkyLight in the same disposable prefix. Verify the connection, display enumeration and an observable pixel buffer. IOFramebuffer enumeration was empty. GPUWrangler selector `0xa0000002` (9,148 bytes each way) returned unsupported and startup continued. Check the second CARenderServer check-in (`0x44f`) and IOSurfaceRoot selector `0xd` result if rendering stalls. Interposition can miss internal calls.
- **Reproduce** — On the VM after staging, run `A4D_HARNESS_WS_SKIP_HID_OPEN=1 A4D_HARNESS_WS_LIMIT_GPU_WAIT=1 A4D_HARNESS_WS_FAKE_WRANGLER=1 bash ~/aqua4darling-work/stage/aqua-vm-apple-windowserver.sh -virtualonly`.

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
