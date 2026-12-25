# Environment variables

The variables Sugarplum reads, plus the outside ones it depends on. The naming rules are in [AGENTS.md](../AGENTS.md#tooling--repo-conventions). The Rust crates read theirs through [`sugarplum_models::env`](../crates/models/src/env.rs); the `SUGARPLUM_SKYLIGHT_*` ones are read only by the pinned build of our own SkyLight. Update this file when you add, rename or remove a variable.

Update any saved `A4D_*` settings to the corresponding `SUGARPLUM_*` names. Rebuild and deploy SkyLight and WindowServer together so both use the same settings.

Set a variable in the environment of the process that reads it:

- The compositor runs on the Linux host.
- Our own SkyLight (the pinned build) and the layer readback library run inside each app in Darling, so pass their variables inside the guest, for example `darling shell /usr/bin/env SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug …`.
- The VM runners set several component variables themselves and overwrite yours. See [Harness](#harness) for the ones they let you choose.

## Darling

| Variable | Read by | Values |
| --- | --- | --- |
| `DARLING_DSMOS_KEY` | `mldr`, with patch [`0002`](../patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch) | The 64-byte key for protected segments, needed to launch Finder. Keep it in the gitignored repo-root `.env`. [`test-dsmos.sh`](../harness/tests/test-dsmos.sh) and [`vm-stage-dsmos-key.sh`](../harness/vm/vm-stage-dsmos-key.sh) read it from that file. Never log or commit it. |
| `DARLING_DYLD_CACHE_PROBE_IMAGE` | The [experimental dyld](../patches/dyld/build-probe.sh) | Colon-separated absolute paths of the images to load from the Big Sur cache. Also needs `DYLD_SHARED_REGION=private` and `DYLD_SHARED_CACHE_DIR`. |

## All Rust components

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_LOG` | Log filter for the compositor, our own SkyLight, the Mach relay and the readback library, in `tracing` directive syntax. Default `info`. Add `sugarplum_skylight_ffi::stubs=debug` to trace our own SkyLight's stub calls. Darling uses its own `STUB_VERBOSE`. `RUST_LOG` is not read. |

## Compositor (`sugarplum-windowserver`)

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT` | XKB layout, optionally with a variant as `layout:variant`. The `--keyboard-layout` argument overrides it. Falls back to `XKB_DEFAULT_LAYOUT` and `XKB_DEFAULT_VARIANT`, then `us`. A layout name over 23 bytes is an error. The [SDDM session launcher](../harness/session/sugarplum-session.sh) resolves it by the same rules and gives the result to the compositor and the apps. Forwarded by `just vm-test`; the SDDM session gets it through the file `~/sugarplum-work/session/keyboard-layout`, which the runner writes for one run and removes at its end. |
| `SUGARPLUM_WINDOWSERVER_LOG_FILE` | Log file path. Default `$XDG_STATE_HOME/sugarplum/windowserver.log` (`~/.local/state/sugarplum/` when `XDG_STATE_HOME` is unset). Screenshots go beside it unless `--screenshot-dir` is given. |
| `SUGARPLUM_WINDOWSERVER_SCALE` | Backing pixels per desktop point (`1` or `2`). Defaults to `2` on HiDPI outputs (`> 1.0`), else `1`. `--scale` overrides it. |

## Mach relay (`sugarplum-mach-relay`)

The relay runs inside Darling as a launchd job and forwards Apple's SkyLight's Mach messages to the compositor.

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_MACH_RELAY_SOCKET` | Compositor socket path as seen inside Darling. Default `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`. |
| `SUGARPLUM_MACH_RELAY_LOG_FILE` | Log file path. Default `/Volumes/SystemRoot/tmp/sugarplum/logs/mach-relay.log`, which is under `/tmp/sugarplum/logs/` on the host. `SUGARPLUM_LOG` filters it. |

## Our own SkyLight

Read by the build that [`build-legacy-skylight.sh`](../scripts/build-legacy-skylight.sh) makes from commit `1dfc727`; Apple's SkyLight reads none of them. It delivers input through the native event port and activates apps with AppKit-defined events. It sends the open-application AppleEvent once, after the first successful compositor connection.

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK` | Compositor socket path as seen inside Darling. Default `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`. |
| `SUGARPLUM_SKYLIGHT_LOG_FILE` | Log file path. Default `/Volumes/SystemRoot/tmp/sugarplum/logs/skylight-<pid>.log`, which is under `/tmp/sugarplum/logs/` on the host. |

## Layer readback library (`sugarplum-layer-readback`)

Inserted into apps that run on Apple's SkyLight (TextEdit and Calculator in `just vm-test paired`, `calculator`, `layout-de` and `textedit-windows`; Finder in `finder`, `finder-folder` and `finder-browse`; Dock in `dock`, `lifecycle`, `bundles`, `db`, `icons` and `dock-launch`, with the TextEdit, Calculator or Finder that the mode starts; all but Dock in `menus` and `menu-perf`; all four, SystemUIServer and ControlCenter, as far as they are started, in the SDDM session); it reads their `CAContext` layers and Dock's surfaces back into the windows' shared buffers and presents them to the compositor. It logs through `sugarplum-logging` and obeys `SUGARPLUM_LOG`.

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_LAYER_READBACK_SOCKET` | Compositor socket path as seen inside Darling. Default `/Volumes/SystemRoot/tmp/sugarplum/windowserver.sock`. |
| `SUGARPLUM_LAYER_READBACK_LOG_FILE` | Log file path. Default `/Volumes/SystemRoot/tmp/sugarplum/logs/layer-readback-<pid>.log`, which is under `/tmp/sugarplum/logs/` on the host. |

## Harness

The `SUGARPLUM_HARNESS_*_VM_*` variables below are read by the Mac-side helpers from the environment first, then from the gitignored repo-root `.env` (parsed with `sed`, never sourced).

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_VM` | Which development VM the host helpers in `harness/vm/` address: `debian` (default, the Darling test VM) or `bigsur` (reference VM). A leading `--vm NAME` overrides it. The Darling workflow scripts refuse `bigsur`. |
| `SUGARPLUM_HARNESS_DEBIAN_VM_DIR`, `SUGARPLUM_HARNESS_BIGSUR_VM_DIR` | The QEMU VM folder (`start.sh`, `vm.conf`, `qemu.pid`, `qmp.sock`, disks). Needed by `vm-up`, `vm-down` and `vm-snapshot`; also supplies the SSH port. Spaces are fine, do not quote them in `.env`. |
| `SUGARPLUM_HARNESS_DEBIAN_VM_USER`, `SUGARPLUM_HARNESS_BIGSUR_VM_USER` | SSH login of the guest. Required. |
| `SUGARPLUM_HARNESS_DEBIAN_VM_PASSWORD`, `SUGARPLUM_HARNESS_BIGSUR_VM_PASSWORD` | Guest password for SSH and `sudo`. Required. Never printed or logged; keep it in the gitignored `.env`. `vm-stage.sh` and `vm-bootstrap.sh` write it into a mode 700 askpass script on the Debian VM. |
| `SUGARPLUM_HARNESS_DEBIAN_VM_PORT`, `SUGARPLUM_HARNESS_BIGSUR_VM_PORT` | Optional host SSH port. Default: `SSH_PORT=` in the VM folder's `vm.conf`, else `2222` (Debian) or `2223` (Big Sur). |
| `SUGARPLUM_HARNESS_MIG_RECORDINGS` | Read by the Rust test `crates/mig/tests/recordings.rs` (through `sugarplum_models::env`): the directory that holds the four `goal27-mig-*` scenario folders of `ws-dtrace.txt` recordings (`logs/vm/bigsur/scenarios-20261221`). Unset or missing, the test prints why and is skipped. Set, it checks that every recorded request of a typed routine encodes back to the bytes it arrived as. |
| `SUGARPLUM_HARNESS_QEMU_IMG` | `qemu-img` binary for `vm-snapshot.sh`. Default: `qemu-img` on `PATH`. |
| `SUGARPLUM_HARNESS_ASKPASS_PASSWORD` | Internal: `vm-ssh.sh` and `vm-scp.sh` set it for the ssh child only so [`vm-askpass.sh`](../harness/vm/vm-askpass.sh) can print it. Do not set it yourself. |

The [harness README](../harness/README.md) describes the scripts.

The SDDM session and the `dock-launch` runner write `SUGARPLUM_RBS_CHILD_LOG` into the RunningBoard shim's prefix configuration. The shim uses it to capture stdout and stderr from apps it launches, in `calculator/app.log` of the log directory. It appends, so a second Calculator of the same login is in the same file.

`just vm-test` runs on the Mac and forwards only `SUGARPLUM_HARNESS_BACKEND`, `SUGARPLUM_HARNESS_APP_LOG`, `SUGARPLUM_HARNESS_PIXEL_REPORT`, `SUGARPLUM_HARNESS_VT`, `SUGARPLUM_HARNESS_DOCK_TIMEOUT`, `SUGARPLUM_HARNESS_DOCK_SWEEP`, `SUGARPLUM_HARNESS_DOCK_MINIMIZE`, `SUGARPLUM_HARNESS_MENU_EXTRA`, `SUGARPLUM_HARNESS_MENU_PERF_ROUNDS`, `SUGARPLUM_HARNESS_MENU_PERF_RAPID_REPEATS`, `SUGARPLUM_HARNESS_MENU_PERF_RAPID_GAP`, `SUGARPLUM_HARNESS_MENU_PERF_SWEEP_SECONDS`, `SUGARPLUM_HARNESS_MENU_OPEN_BUDGET_MS`, `SUGARPLUM_HARNESS_MENU_SWITCH_BUDGET_MS`, `SUGARPLUM_HARNESS_MENU_GAP_BUDGET_MS`, `SUGARPLUM_HARNESS_OS_LOG_DEBUG`, `SUGARPLUM_WINDOWSERVER_SCALE`, `SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT`, `SUGARPLUM_HARNESS_GOTO_PATH`, `SUGARPLUM_HARNESS_FINDER_BINDING_TRACE`, `SUGARPLUM_HARNESS_FINDER_ALPHA_POINT`, `SUGARPLUM_HARNESS_FINDER_BROWSE_ARROW`, `SUGARPLUM_HARNESS_SKYLIGHT_TRACE`, `SUGARPLUM_HARNESS_TRACE_BACKTRACE`, `SUGARPLUM_HARNESS_TRACE_FILTER`, `SUGARPLUM_HARNESS_TRACE_SKIP`, `SUGARPLUM_HARNESS_TRACE_MAX_CALLS`, `SUGARPLUM_HARNESS_COMPOSITOR_EXIT` and `SUGARPLUM_HARNESS_CALCULATOR_CLICKS` from your environment to the VM. Set the others on the VM command line, for example `harness/vm/vm-ssh.sh 'SUGARPLUM_HARNESS_ATTEMPTS=1 bash ~/sugarplum-work/stage/sugarplum-vm-native-events.sh'`.

### Native event runner

[`sugarplum-vm-native-events.sh`](../harness/tests/sugarplum-vm-native-events.sh), [`sugarplum-vm-finder.sh`](../harness/tests/sugarplum-vm-finder.sh) and [`sugarplum-vm-dock.sh`](../harness/tests/sugarplum-vm-dock.sh) also read `SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT` (default `us`), pass it on and write the same layout to the prefix's HIToolbox preferences for the apps on Apple's SkyLight ([layouts](../harness/tests/sugarplum-vm-keyboard-layout.py)). `layout-de` and `suite` choose their own.

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_LSD_EXTRA_IMAGES` | Optional colon-separated cache images appended to the Apple daemon’s image list on the VM. |
| `SUGARPLUM_HARNESS_MODE` | `paired` (default), `calculator`, `layout-de` or `textedit-windows` in the native runner. `menus` runs the three-app check in the Finder runner and selects DRM, and so does `menu-perf` for the menu timings. `just vm-test` sets it from its argument. |
| `SUGARPLUM_HARNESS_ATTEMPTS` | Launch attempts per app. Default `1`: a failed start fails the run. |
| `SUGARPLUM_HARNESS_COMPOSITOR_EXIT` | `1`, in `calculator` only: once Calculator's window is drawn, stop the compositor, wait 3 s and print `APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=yes\|no` (`skipped` if the window was not drawn). It shows from outside whether a write to the gone compositor's socket kills the app (`SO_NOSIGPIPE` under Darling). Forwarded by `just vm-test`. Default off. |
| `SUGARPLUM_HARNESS_CALCULATOR_CLICKS` | `0` skips the clicks, the typing and the menu step in `calculator`; by default, once Calculator's window is up, the runner clicks its `2`, `+`, `3` and `=` buttons (centres from the 232x321 window's button grid) and takes `apple-skylight-result.png`, then types Escape, `4`, `+`, `5` and `=` and takes `apple-skylight-typed.png`, then opens the View menu and chooses Scientific, opens it again and chooses Basic, and prints an `APPLE_SKYLIGHT_MENU` line after each of the four clicks. `APPLE_SKYLIGHT_RESULT` is degraded if a menu is not open or closed as it should be, and does not require menus with `0`. Nothing reads the screenshots; `APPLE_SKYLIGHT_EVENTS` shows what the server queued. The other modes do not read it. Forwarded by `just vm-test`. Default on. |
| `SUGARPLUM_HARNESS_WINDOWSERVER_BIN` | On the Mac, for `just vm-test`: another compositor to test on purpose instead of the current tree's. The run says `NOT THE CURRENT TREE` (see [Current binaries](../harness/README.md#current-binaries)). On the VM, the runners' compositor binary; default `~/sugarplum-work/bin/sugarplum-windowserver`. |
| `SUGARPLUM_HARNESS_MANIFEST` | Set by `just vm-test`, not by hand: the hash of the staged manifest, which `aqua_check_binaries` in [`sugarplum-vm-binaries.sh`](../harness/tests/sugarplum-vm-binaries.sh) requires. Without it a run ends with `BINARIES UNKNOWN`. |
| `DPREFIX` | Darling prefix, also read by the cache stress script. Default `~/sugarplum-work/prefix-apple-skylight` (`prefix-calculator-vm` in the cache stress script). |

### SDDM session

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_WORK` | Work directory of [`sugarplum-session.sh`](../harness/session/sugarplum-session.sh) and [`sugarplum-vm-gc.sh`](../harness/tests/sugarplum-vm-gc.sh). Default `$HOME/sugarplum-work`. For the offline tests only. |
| `SUGARPLUM_HARNESS_WINDOWSERVER_BIN` | Also read by the session launcher (default `$SUGARPLUM_HARNESS_WORK/bin/sugarplum-windowserver`). |
| `SUGARPLUM_HARNESS_SDDM_DEADLINE` | Seconds the [`sugarplum-vm-sddm-session.sh check`](../harness/tests/sugarplum-vm-sddm-session.sh) run may take before its steps time out. Default `300`. The watchdog waits 30 s longer. |
| `SUGARPLUM_HARNESS_MENU_EXTRA` | `both` (default), `eject` or `timemachine`. Selects the Big Sur menu extras to load and test together or individually during `just vm-test systemuiserver`. |
| `SUGARPLUM_HARNESS_MENU_PERF_RAPID_REPEATS` | Times `just vm-test menu-perf` clicks through File, Edit, View, Go, Window and Help with no wait between clicks (default 5). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_PERF_RAPID_GAP` | Seconds between the rapid-fire clicks of `menu-perf` (default 0.1, about ten clicks a second). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_PERF_ROUNDS` | Rounds of single File, Edit and View opens in `menu-perf` (default 2). The first two rounds also sweep the pointer over View's items. Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_PERF_SWEEP_SECONDS` | Length of each pointer sweep over View's items in `menu-perf` (default 3). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_OPEN_BUDGET_MS` | `menu-perf` fails if the 90th-percentile time from a menu bar click to a menu showing (single opens; the rapid-fire burst is only reported) is over this (default 500). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_SWITCH_BUDGET_MS` | `menu-perf` fails if a menu opens later than this after the pointer, moving along the menu bar with a menu open, reaches its title (default 750). Closing the open menu takes about 300 ms of that. Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_MENU_GAP_BUDGET_MS` | `menu-perf` fails if the 90th-percentile gap between frames of an open menu during a pointer sweep is over this (default 400). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_GC_KEEP_RUNS` | Run logs of each kind that [`sugarplum-vm-gc.sh`](../harness/tests/sugarplum-vm-gc.sh) keeps regardless of age. Default `5`. |
| `SUGARPLUM_HARNESS_GC_AGE_HOURS` | Hours without a change before the garbage collector deletes anything other than system logs, run-log prefix copies and `/tmp` files. Default `24`. |
| `SUGARPLUM_HARNESS_GC_TMP` | Directory it cleans window and run files from. Default `/tmp`. For the offline test only. |
| `DPREFIX` | The launcher shuts this Darling prefix down at the end of the session. Default `$SUGARPLUM_HARNESS_WORK/prefix-apple-desktop`. |

### Finder runners

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_GOTO_PATH` | Absolute path typed into Go to Folder. Default `~/FinderTest`. Browse mode accepts only the default. |
| `SUGARPLUM_HARNESS_FINDER_INPUT` | `1` drives the mouse and keyboard. Set by `vm-test` for `finder-folder` and `finder-browse`. |
| `SUGARPLUM_HARNESS_FINDER_BROWSE` | `1` runs the browse sequence. Set by `vm-test` for `finder-browse`. |
| `SUGARPLUM_HARNESS_FINDER_ALPHA_POINT` | `x,y` of `Alpha.txt` in compositor coordinates. Default `379,208`. |
| `SUGARPLUM_HARNESS_FINDER_BROWSE_ARROW` | `right` (default) or `down`. |
| `SUGARPLUM_HARNESS_FINDER_BINDING_TRACE` | `1` records the gdb binding trace. |
| `SUGARPLUM_HARNESS_FINDER_BINDINGS` | `1` makes [`sugarplum-vm-finder-images.sh`](../harness/tests/sugarplum-vm-finder-images.sh) add images for missing framework symbols. |
| `SUGARPLUM_HARNESS_FINDER_DATA_MAPPING` | `0` skips preparing `System/Volumes/Data`. Default `1`. |
| `SUGARPLUM_HARNESS_DOCK_MINIMIZE` | Set to 1 to run `dock-launch`'s minimize check after its launch checks: Cmd+M with Calculator active must take its window off screen, and a click on its Dock tile must bring it back. Off by default, because minimizing does not work under Darling yet (the run prints a `SKIP` line). Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_DOCK_SWEEP` | Set to 1 to make `dock-launch` measure frame rate with a pointer sweep over the magnified Dock instead of running its launch checks. Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_DOCK_TIMEOUT` | Seconds [`sugarplum-vm-dock.sh`](../harness/tests/sugarplum-vm-dock.sh) lets Dock run. Integer 10 to 600, default 45. Forwarded by `vm-test`. The `apple-lifecycle` and `apple-bundles` runners use a fixed 540-second limit. |
| `SUGARPLUM_HARNESS_IMAGES_APP` | `finder` (default) or `dock`. Selects the app [`sugarplum-vm-finder-images.sh`](../harness/tests/sugarplum-vm-finder-images.sh) probes and whose image list it extends. |
| `SUGARPLUM_HARNESS_CHECK_FREADLINK` | `1` runs the descriptor readlink test. `vm-test` sets it for every Finder mode. |
| `SUGARPLUM_HARNESS_CHECK_FINDER_PAGE` | `1` runs the [initializer page check](../harness/README.md#finder-initializer-page-check). |

### DRM and thermal

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_PIXEL_REPORT` | `1` makes the pixel checks of the desktop runner (`systemuiserver`, `controlcenter`, `desktop-session`) report every mismatch (`Unexpected pixels in … expected …, got <hash>`) and continue, then fail at the end, so one run collects every new reference hash. `layout-de` ignores it: a wrong text always fails that run. Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_OS_LOG_DEBUG` | `1` turns on debug-level os_log in the Mac processes the VM runners start: they put `OS_ACTIVITY_MODE=debug` in the environment of the apps (`darling shell /usr/bin/env ...`, and the apps RunningBoard starts through its environment file) and in the wrappers that start Apple's `launchservicesd`, `iconservicesd` and `iconservicesagent`. Unset or `0`: debug messages stay dropped, as on macOS, except where a check reads them: in Dock's own process in the Dock database runs (`db`, `icons`, `dock-launch`), for its "Loaded LS database" message, and in the two icon services in `icons`. Forwarded by `just vm-test`; the SDDM session gets it through the file `~/sugarplum-work/session/os-log-debug` that the SDDM runner writes or removes. |
| `SUGARPLUM_HARNESS_APP_LOG` | Extra `SUGARPLUM_LOG` filters appended for the apps a runner launches inside Darling. On Apple's SkyLight (the native, Finder, `menus` and Dock runners, and Dock, Finder, Calculator, TextEdit, SystemUIServer and ControlCenter in the SDDM session) it defaults to `sugarplum_layer_readback=debug`, for `layer-readback.log`. For Dock the default leaves out `sugarplum_layer_readback::bitmap`, which at `debug` writes every frame to a file. It does not reach what the session starts itself: Dock, Finder and the Calculator of the Dock tile. On ours, for example `sugarplum_skylight::input_trace=debug` shows per-event input and the answers of the button and modifier state calls in `skylight.log`. Forwarded by `vm-test`. |
| `SUGARPLUM_HARNESS_BACKEND` | `winit` (default) runs the compositor nested in KDE. `drm` runs it on a spare VT under seatd in the native and Finder runners, through [`sugarplum-vm-backend.sh`](../harness/tests/sugarplum-vm-backend.sh). |
| `SUGARPLUM_HARNESS_VT` | Virtual terminal for the DRM smoke and the `drm` backend. Default `8`. KDE's VT (tty1, or tty2 with SDDM autologin), any VT a logind session is on (SDDM's greeter, a Sugarplum session) and any VT with a process on it are refused. |
| `SUGARPLUM_HARNESS_VT_DEADLINE` | Seconds before the watchdog returns to KDE's VT. Default `600`. |
| `SUGARPLUM_HARNESS_VT_ROUNDTRIP_OUT` | Log directory for [`sugarplum-vm-vt-roundtrip.sh`](../harness/tests/sugarplum-vm-vt-roundtrip.sh). Default is a timestamped directory under `~/sugarplum-work/logs/`. |
| `SUGARPLUM_HARNESS_THERMAL_STREAM` | `1` reads host thermal states from file descriptor 3. Set by `vm-test`; don't set it by hand. |

### macOS reference probe

Used by [`harness/macos-probe/`](../harness/macos-probe/README.md) inside the Big Sur VM (the tracer reads the first three from the traced app's environment).

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_HARNESS_TRACE_DIR` | Directory of the tracer's `<procname>-<pid>.jsonl` files. Default `/tmp/sugarplum-trace`. `launch.sh --trace` points a sandboxed app at `~/Library/Containers/<bundle id>/Data/sugarplum-trace`, the only place it may write. |
| `SUGARPLUM_HARNESS_TRACE_BACKTRACE` | Frames of backtrace recorded with every traced call, symbolized with `dladdr`. Integer 0 to 32, default `0` (none). |
| `SUGARPLUM_HARNESS_TRACE_FILTER` | Comma-separated SkyLight function names the tracer logs, hand-written and generic wrappers alike. Default: all. |
| `SUGARPLUM_HARNESS_TRACE_SKIP` | Comma-separated function names the tracer never logs (hand-written and generic wrappers; generic ones are still counted in `_trace_counts`). Default: none. |
| `SUGARPLUM_HARNESS_TRACE_MAX_CALLS` | Per-function cap on logged calls of the generic wrappers, per process. At the cap the tracer writes one `_trace_capped` record and stops logging that function; calls keep being counted. Integer, default `10000`, `0` = unlimited. |
| `SUGARPLUM_HARNESS_SKYLIGHT_TRACE` | Read by the Debian-VM runners through `sugarplum-vm-trace.sh`. `1` inserts the staged `libsugarplum-trace.dylib` into the Calculator, TextEdit, Finder and Dock they launch under Darling (`just vm-test` modes `paired`, `calculator`, `menus`, `menu-perf`, `finder`, `finder-folder`, `finder-browse`, `dock`, `dock-launch`) and sets `SUGARPLUM_HARNESS_TRACE_DIR` to a `trace` directory in that app's log directory; the four `TRACE_*` variables above are passed on when set. `just vm-test` then also builds and stages the dylib. Default: off. |
| `SUGARPLUM_HARNESS_PROBE_SOCKET` | Unix socket of `SugarplumProbe.app` and `probectl.py`. Default `/tmp/sugarplum-probe.sock` (mode 0600). |
| `SUGARPLUM_HARNESS_PROBE_HOME` | Guest directory `launch.sh` looks in for `libsugarplum-trace.dylib` and writes app logs to. Default `~/sugarplum-probe`. |
| `SUGARPLUM_HARNESS_SUDO_PASSWORD` | Read by the guest scripts `launch.sh` and `tcc.sh` for `sudo -S`; without it `sudo` prompts. Set it only on the command line of one run, never in a file. |

## Builds

| Variable | Values and default |
| --- | --- |
| `SUGARPLUM_BUILD_OVERLAY_DIR` | Output directory of [`build-compat-overlays.sh`](../overlays/build-compat-overlays.sh) and [`build-legacy-skylight.sh`](../scripts/build-legacy-skylight.sh). Default `dist/overlays/`. |
| `SUGARPLUM_BUILD_PROBE_DIR` | Output directory of [`harness/macos-probe/build.sh`](../harness/macos-probe/build.sh), also read by `deploy.sh`. Default `dist/macos-probe/`. |
| `SUGARPLUM_HARNESS_INSTALLER` | Big Sur 20G1443 installer for [`ota-source.sh`](../harness/tools/ota-source.sh): `InstallAssistant.pkg`, a createinstallmedia `.iso`/`.dmg`, a `SharedSupport.dmg`, an `Install macOS*.app` folder or the OTA zip. Default `InstallAssistant.pkg` in the repository root. Read by [`extract-finder-icons.sh`](../harness/tools/extract-finder-icons.sh), [`extract-bootstrap-media.sh`](../harness/tools/extract-bootstrap-media.sh) and `vm-bootstrap.sh` (`--installer` overrides it). |
| `SUGARPLUM_HARNESS_OTA_ZIP` | An already open OTA zip. `ota-source.sh` uses it without mounting anything; `extract-bootstrap-media.sh` sets it so its children share one mount. |
| `SUGARPLUM_HARNESS_TMPDIR` | Directory (default `media/`) where `ota-source.sh` unpacks `SharedSupport.dmg` from a pkg. Needs about 13 GB free. |
| `SUGARPLUM_HARNESS_DARLING_ROOT` | Stock Darling root read by [`sugarplum-vm-prefix.sh`](../harness/tests/sugarplum-vm-prefix.sh). Default `/usr/local/libexec/darling`. Only [`test-prefix.sh`](../harness/tests/test-prefix.sh) changes it. |

[`cross-build-darling.sh`](../scripts/cross-build-darling.sh) passes `SUGARPLUM_CROSS_BUILD_JOBS`, `SUGARPLUM_CROSS_BUILD_COMMIT`, `SUGARPLUM_CROSS_BUILD_MODE`, `SUGARPLUM_CROSS_BUILD_TARGETS` and `SUGARPLUM_CROSS_BUILD_BASE_IMAGE_DIGEST` into its container. Use its command-line options instead of setting these on the Mac.

## Agent lock

| Variable | Read by | Values |
| --- | --- | --- |
| `SUGARPLUM_AGENT_LOCK_ID` | [`agent-lock.sh`](../scripts/agent-lock.sh), also through the [`pre-commit` hook](../scripts/git-hooks/pre-commit) | The agent's id in `.agent-lock`, as printed by `take`; `--id` overrides it. Default: Claude Code's session id, if any. |

## Outside variables

| Variable | Use here |
| --- | --- |
| `TZ` | The ControlCenter test passes the VM’s zone name when `/etc/localtime` resolves under `/usr/share/zoneinfo/`. |
| `LIBSEAT_BACKEND` | Set to `seatd` by the DRM runners for the compositor's libseat session. The SDDM session launcher sets `logind` so the compositor uses the logind session SDDM created, because seatd would otherwise be picked first. |
| `STUB_VERBOSE` | Any value makes Darling's stock stubs print their calls. |
| `LS_DATABASE_DIR` | Big Sur LaunchServices user container override. The isolated `apple-db` job sets it to `/var/db/aqua-lsd` for `lsd` to bypass a failed `_dirhelper` lookup. |
| `DYLD_SHARED_REGION`, `DYLD_SHARED_CACHE_DIR`, `DYLD_INSERT_LIBRARIES`, `OBJC_DISABLE_PREOPTIMIZATION` | [Required for Big Sur AppKit](VM_TESTING.md). |
| `AR` | Set to Apple's `ar` for Mac tests if GNU binutils comes first in `PATH`. |
| `OS_ACTIVITY_MODE` | The variable macOS uses for os_log's debug level. [`crash_trace.c`](../overlays/src/crash_trace.c), inserted into the apps, `launchservicesd` and the icon services, reads it once: debug-level os_log messages are dropped unless it is `debug`. The VM runners set it for a run with `SUGARPLUM_HARNESS_OS_LOG_DEBUG=1`, and always for the few processes whose debug messages a check reads. See [Darling gaps](internals/darling-gaps.md#debug-level-os_log). |
