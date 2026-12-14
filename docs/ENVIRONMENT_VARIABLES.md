# Environment variables

The variables aqua4darling reads, plus the outside ones it depends on. The naming rules are in [AGENTS.md](../AGENTS.md#tooling--repo-conventions). Update this file when you add, rename or remove a variable.

Set a variable in the environment of the process that reads it:

- The compositor runs on the Linux host.
- SkyLight runs inside each app in Darling, so pass its variables inside the guest, for example `darling shell /usr/bin/env A4D_SKYLIGHT_EVENT_PATH=direct …`.
- The VM runners set several component variables themselves and overwrite yours. See [Harness](#harness) for the ones they let you choose.

## Darling

| Variable | Read by | Values |
| --- | --- | --- |
| `DARLING_DSMOS_KEY` | `mldr`, with patch [`0002`](../patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch) | The 64-byte key for protected segments, needed to launch Finder. Keep it in the gitignored repo-root `.env`. [`test-dsmos.sh`](../harness/tests/test-dsmos.sh) and [`vm-stage-dsmos-key.sh`](../harness/vm/vm-stage-dsmos-key.sh) read it from that file. Never log or commit it. |
| `DARLING_DYLD_CACHE_PROBE_IMAGE` | The [experimental dyld](../patches/dyld/build-probe.sh) | Colon-separated absolute paths of the images to load from the Big Sur cache. Also needs `DYLD_SHARED_REGION=private` and `DYLD_SHARED_CACHE_DIR`. |

## Compositor (`a4d-windowserver`)

| Variable | Values and default |
| --- | --- |
| `A4D_WINDOWSERVER_KEYBOARD_LAYOUT` | XKB layout, optionally with a variant as `layout:variant`. Falls back to `XKB_DEFAULT_LAYOUT` and `XKB_DEFAULT_VARIANT`, then `us`. |
| `A4D_WINDOWSERVER_LOG_FILE` | Log file path. Default `$HOME/aqua4darling-work/logs/windowserver.log`. Screenshots go beside it unless `--screenshot-dir` is given. |

## SkyLight

| Variable | Values and default |
| --- | --- |
| `A4D_SKYLIGHT_WINDOWSERVER_SOCK` | Compositor socket path as seen inside Darling. Default `/Volumes/SystemRoot/tmp/aqua-windowserver.sock`. |
| `A4D_SKYLIGHT_EVENT_PATH` | `direct` uses the `sendEvent:` bridge. Anything else uses the native event port. |
| `A4D_SKYLIGHT_ACTIVATION_MODE` | `api` activates apps with the AppKit methods. See the [activation notes](archive/checkpoints.md#app-activation-on-the-debian-13-vm). |
| `A4D_SKYLIGHT_SEND_OPEN_APPLICATION` | `1` sends the open-application event after the first compositor connection. |
| `A4D_SKYLIGHT_STUB_VERBOSE` | Any value prints calls to the overlay's stubs. Darling's own stubs use `STUB_VERBOSE`. |
| `A4D_SKYLIGHT_LOG_FILE` | Log file path. Default `/tmp/aqua4darling-skylight-<pid>.log`. |

## Harness

The [harness README](../harness/README.md) describes the scripts.

`just vm-test` runs on the Mac and forwards only `A4D_HARNESS_BACKEND`, `A4D_HARNESS_VT`, `A4D_HARNESS_DOCK_TIMEOUT`, `A4D_HARNESS_MENU_EXTRA`, `A4D_HARNESS_GOTO_PATH`, `A4D_HARNESS_FINDER_BINDING_TRACE`, `A4D_HARNESS_FINDER_ALPHA_POINT` and `A4D_HARNESS_FINDER_BROWSE_ARROW` from your environment to the VM. Set the others on the VM command line, for example `harness/vm-ssh.sh 'A4D_HARNESS_ATTEMPTS=1 bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh'`.

### Native event runner

[`aqua-vm-native-events.sh`](../harness/tests/aqua-vm-native-events.sh) also reads `A4D_SKYLIGHT_EVENT_PATH` (default `native`) and `A4D_WINDOWSERVER_KEYBOARD_LAYOUT` (default `us`) and passes them on.

| Variable | Values and default |
| --- | --- |
| `A4D_HARNESS_LSD_EXTRA_IMAGES` | Optional colon-separated cache images appended to the Apple daemon’s image list on the VM. |
| `A4D_HARNESS_MODE` | `paired` (default), `calculator` or `layout-de` in the native runner. `menus` runs the three-app check in the Finder runner and selects DRM. `just vm-test` sets it from its argument. |
| `A4D_HARNESS_ATTEMPTS` | Launch attempts per app. Default `5`. |
| `A4D_HARNESS_NATIVE_EVENTS_ARTIFACTS` | Directory with the builds to install. Default `~/aqua4darling-work/stage/native-events`. |
| `A4D_HARNESS_NATIVE_EVENTS_BACKUP` | Where prior builds are saved. Default `~/aqua4darling-work/backup-pre-native-events`. |
| `A4D_HARNESS_WINDOWSERVER_BIN` | Compositor binary, also read by the DRM smoke. Default `~/aqua4darling-work/bin/a4d-windowserver`. |
| `DPREFIX` | Darling prefix, also read by the cache stress script. Default `~/aqua4darling-work/prefix-calculator-vm`. |

### SDDM session

| Variable | Values and default |
| --- | --- |
| `A4D_HARNESS_WORK` | Work directory of [`aqua4darling-session.sh`](../harness/session/aqua4darling-session.sh) and [`aqua-vm-gc.sh`](../harness/tests/aqua-vm-gc.sh). Default `$HOME/aqua4darling-work`. For the offline tests only. |
| `A4D_HARNESS_WINDOWSERVER_BIN` | Also read by the session launcher (default `$A4D_HARNESS_WORK/bin/a4d-windowserver`). |
| `A4D_HARNESS_SDDM_DEADLINE` | Seconds the [`aqua-vm-sddm-session.sh check`](../harness/tests/aqua-vm-sddm-session.sh) run may take before its steps time out. Default `300`. The watchdog waits 30 s longer. |
| `A4D_HARNESS_WS_ALLOW_SESSION` | Set to `1` on the VM to log queried entitlements and grant `com.apple.private.sessionmanager` in `windowserver-trace.dylib` for the isolated WindowServer probe. Defaults to `0`. |
| `A4D_HARNESS_WS_CLIENT_PROBE` | Set to `1` on the VM to run [`windowserver-client-probe.m`](../harness/tools/windowserver-client-probe.m) in the same prefix once the WindowServer probe publishes `com.apple.windowserver.active`. Defaults to `0`. |
| `A4D_HARNESS_WS_CREATE_SESSION` | Set to `1` on the VM to make [`windowserver-client-probe.m`](../harness/tools/windowserver-client-probe.m) create and switch to a graphical session for its audit session ID before opening a SkyLight connection. Defaults to `0`. |
| `A4D_HARNESS_WS_DUMP_IOSURFACE` | Set to `1` on the VM to make [`aqua-vm-apple-windowserver.sh`](../harness/tests/aqua-vm-apple-windowserver.sh) provision a world-writable dump directory inside the prefix, pass `A4D_HARNESS_WS_DUMP_IOSURFACE_DIR`, and copy dumped `iosurface-*.ppm` frames into the run log directory on cleanup. Defaults to `0`. |
| `A4D_HARNESS_WS_DUMP_IOSURFACE_DIR` | Directory inside the Darling prefix where `windowserver-trace.dylib` writes raw and gray-composited PPM dumps for released non-zero synthetic BGRA IOSurfaces. Empty/disabled by default. |
| `A4D_HARNESS_WS_FAKE_IOSURFACE` | Set to `1` on the VM to simulate an in-process `IOSurfaceRoot` service (`0xd`, `0x0`, `0x1`, `0x2`, `0x3`, `0x9`–`0x20`) in the isolated WindowServer process only. Defaults to `0`. |
| `A4D_HARNESS_WS_FAKE_WRANGLER` | Set to `1` on the VM to simulate a missing AppleGPUWrangler service, type 0 client, version handshake, publish wait and static interest registration in the WindowServer probe. Defaults to `0`. |
| `A4D_HARNESS_WS_FIX_MK_TIMER` | Set to `1` on the VM to forward `mk_timer_arm_leeway` calls in `windowserver-trace.dylib` to `mk_timer_arm` (bypassing unimplemented Mach trap 95). Defaults to `0`. |
| `A4D_HARNESS_WS_LAUNCHD` | Set to `1` on the VM to boot Apple's WindowServer as a root `LaunchDaemon` (`com.apple.WindowServer.plist`) declaring its Mach services instead of starting it from `darling shell`. Defaults to `0`. |
| `A4D_HARNESS_WS_LIMIT_GPU_WAIT` | Set to `1` on the VM to call Apple's `GPUWranglerOpenWithTimeout(100)` instead of waiting indefinitely in the WindowServer probe. Defaults to `0`. |
| `A4D_HARNESS_WS_LOG_OSLOG` | Set to `1` on the VM to trace non-debug `os_log` messages (`os_log_type_enabled` and `_os_log*_impl`) through `windowserver-trace.dylib`. Defaults to `0`. |
| `A4D_HARNESS_WS_SKIP_HID_OPEN` | Set to `1` on the VM to simulate a successful `IOHIDEventSystemOpen` in the isolated WindowServer probe. Defaults to `0` (real call). No input is delivered by the simulation. |
| `A4D_HARNESS_WS_STRIP_TG_TRACKING` | Set to `1` on the VM to clear `MPO_TG_BLOCK_TRACKING` (and `work_interval_port`) in `windowserver-trace.dylib` `mach_port_construct` calls for the isolated WindowServer probe. Defaults to `0`. |
| `A4D_HARNESS_MENU_EXTRA` | `both` (default), `eject` or `timemachine`. Selects the Big Sur menu extras to load and test together or individually during `just vm-test systemuiserver`. |
| `A4D_HARNESS_GC_KEEP_RUNS` | Run logs of each kind that [`aqua-vm-gc.sh`](../harness/tests/aqua-vm-gc.sh) keeps regardless of age. Default `5`. |
| `A4D_HARNESS_GC_AGE_HOURS` | Hours without a change before the garbage collector deletes anything other than system logs, run-log prefix copies and `/tmp` files. Default `24`. |
| `A4D_HARNESS_GC_TMP` | Directory it cleans window and run files from. Default `/tmp`. For the offline test only. |
| `DPREFIX` | The launcher shuts this Darling prefix down at the end of the session. Default `$A4D_HARNESS_WORK/prefix-apple-desktop`. |

### Finder runners

| Variable | Values and default |
| --- | --- |
| `A4D_HARNESS_GOTO_PATH` | Absolute path typed into Go to Folder. Default `~/FinderTest`. Browse mode accepts only the default. |
| `A4D_HARNESS_FINDER_INPUT` | `1` drives the mouse and keyboard. Set by `vm-test` for `finder-folder` and `finder-browse`. |
| `A4D_HARNESS_FINDER_BROWSE` | `1` runs the browse sequence. Set by `vm-test` for `finder-browse`. |
| `A4D_HARNESS_FINDER_ALPHA_POINT` | `x,y` of `Alpha.txt` in compositor coordinates. Default `379,208`. |
| `A4D_HARNESS_FINDER_BROWSE_ARROW` | `right` (default) or `down`. |
| `A4D_HARNESS_FINDER_BINDING_TRACE` | `1` records the gdb binding trace. |
| `A4D_HARNESS_FINDER_BINDINGS` | `1` makes [`aqua-vm-finder-images.sh`](../harness/tests/aqua-vm-finder-images.sh) add images for missing framework symbols. |
| `A4D_HARNESS_FINDER_DATA_MAPPING` | `0` skips preparing `System/Volumes/Data`. Default `1`. |
| `A4D_HARNESS_DOCK_TIMEOUT` | Seconds [`aqua-vm-dock.sh`](../harness/tests/aqua-vm-dock.sh) lets Dock run. Integer 10 to 600, default 45. Forwarded by `vm-test`. The `apple-lifecycle` and `apple-bundles` runners use a fixed 540-second limit. |
| `A4D_HARNESS_IMAGES_APP` | `finder` (default) or `dock`. Selects the app [`aqua-vm-finder-images.sh`](../harness/tests/aqua-vm-finder-images.sh) probes and whose image list it extends. |
| `A4D_HARNESS_CHECK_FREADLINK` | `1` runs the descriptor readlink test. `vm-test` sets it for every Finder mode. |
| `A4D_HARNESS_CHECK_FINDER_PAGE` | `1` runs the [initializer page check](../harness/README.md#finder-initializer-page-check). |

### DRM and thermal

| Variable | Values and default |
| --- | --- |
| `A4D_HARNESS_BACKEND` | `winit` (default) runs the compositor nested in KDE. `drm` runs it on a spare VT under seatd in the native and Finder runners, through [`aqua-vm-backend.sh`](../harness/tests/aqua-vm-backend.sh). |
| `A4D_HARNESS_VT` | Virtual terminal for the DRM smoke and the `drm` backend. Default `8`. VT 1 (KDE) and 2 (SDDM's greeter) are refused. |
| `A4D_HARNESS_VT_DEADLINE` | Seconds before the watchdog returns to tty1. Default `600`. |
| `A4D_HARNESS_VT_ROUNDTRIP_OUT` | Log directory for [`aqua-vm-vt-roundtrip.sh`](../harness/tests/aqua-vm-vt-roundtrip.sh). Default is a timestamped directory under `~/aqua4darling-work/logs/`. |
| `A4D_HARNESS_THERMAL_STREAM` | `1` reads host thermal states from file descriptor 3. Set by `vm-test`; don't set it by hand. |

## Builds

| Variable | Values and default |
| --- | --- |
| `A4D_BUILD_OVERLAY_DIR` | Output directory of [`build-compat-overlays.sh`](../overlays/build-compat-overlays.sh). Default `dist/overlays/`. |

[`cross-build-darling.sh`](../scripts/cross-build-darling.sh) passes `A4D_CROSS_BUILD_JOBS`, `A4D_CROSS_BUILD_COMMIT`, `A4D_CROSS_BUILD_MODE`, `A4D_CROSS_BUILD_TARGETS` and `A4D_CROSS_BUILD_BASE_IMAGE_DIGEST` into its container. Use its command-line options instead of setting these on the Mac.

## Outside variables

| Variable | Use here |
| --- | --- |
| `RUST_LOG` | Log filter for the Rust components. Default `info`. |
| `LIBSEAT_BACKEND` | Set to `seatd` by the DRM runners for the compositor's libseat session. The SDDM session launcher sets `logind` so the compositor uses the logind session SDDM created, because seatd would otherwise be picked first. |
| `STUB_VERBOSE` | Any value makes Darling's stock stubs print their calls. |
| `LS_DATABASE_DIR` | Big Sur LaunchServices user container override. The isolated `apple-db` job sets it to `/var/db/aqua-lsd` for `lsd` to bypass a failed `_dirhelper` lookup. |
| `DYLD_SHARED_REGION`, `DYLD_SHARED_CACHE_DIR`, `DYLD_INSERT_LIBRARIES`, `OBJC_DISABLE_PREOPTIMIZATION` | [Required for Big Sur AppKit](../AGENTS.md#vm-test-constraints). |
| `AR` | Set to Apple's `ar` for Mac tests if GNU binutils comes first in `PATH`. |
