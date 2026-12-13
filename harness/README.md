# harness

Scripts that agents wrote while working and kept because they automate part of the workflow. Each one solved a concrete problem in a session. Add new ones here with a line in the tables below.

## Host-side helpers (run on the Mac)

They reach the Debian 13 development VM at `127.0.0.1:2222` with the login from [`AGENTS.md`](../AGENTS.md). Password login goes through `SSH_ASKPASS`, so no TTY or SSH key is needed.

| Script | Purpose |
| --- | --- |
| [`archive-vm-logs.py`](archive-vm-logs.py) | Runs through `just archive-vm-logs` after evidence is staged. Keeps five Git-tracked evidence batches, merges older files into the verified Zstandard archive and updates Markdown citations. `--check` checks the staged batch count. See [Debian 13 evidence](../dist/logs/README.md). |
| [`build-apple-lsd.sh`](build-apple-lsd.sh) | Extracts/thins Big Sur `launchservicesd`, builds `RunningBoard` and [`apple-lsd-shim.c`](apple-lsd-shim.c), checks the `SkyLight` overlay exports/load commands and stages them to `stage/apple-lsd/` on the VM. Called automatically by `vm-stage.sh` unless `A4D_HARNESS_LSD=rust`. |
| [`build-apple-lsd-list.sh`](build-apple-lsd-list.sh) | Builds [apple-lsd-list.c](apple-lsd-list.c) for Intel Big Sur, checks the load commands and stages the read-only XPC query in `stage/apple-lsd/`. Run once before `just vm-test apple-lifecycle` and after changing the probe. |
| [`build-finder-compat.sh`](build-finder-compat.sh) | Builds the Intel Finder eligibility overlay with the XPC empty-array constructor and Linux x86_64 descriptor readlink wrapper. Checks both exports and the fixup format and builds the descriptor test, service probe and optional Finder page comparison tracer. Deploy only to the Darling Finder prefix. |
| [`dsmos-decrypt.sh`](dsmos-decrypt.sh) | Mac-side. Writes a decrypted thin x86_64 copy of a DSMOS-protected Mach-O (key from `DARLING_DSMOS_KEY` or `.env`, never printed) so `otool` and `objdump` can read it: `harness/dsmos-decrypt.sh media/20G1443/root/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock media/20G1443/decrypted/Dock`. Builds [`dsmos-decrypt.c`](dsmos-decrypt.c) with the sources from patch `0002`, decrypts every `SG_PROTECTED_VERSION_1` segment page by page, clears the flag and prints the page counts. Refuses output outside the gitignored `media/`. `--self-test` decrypts the Finder and checks its entry prologue. |
| [`extract-finder-icons.sh`](extract-finder-icons.sh) | Mounts the local installer read-only on macOS, checks the OTA build and extracts CoreTypes and icon framework resources into gitignored media. Use `--glyphs` for CoreGlyphs/CoreGlyphsPrivate bundles, or `--launchservicesd` for `launchservicesd`. |
| [`finder-goto-bisect.sh`](finder-goto-bisect.sh) | Mac-side driver. Runs `just vm-test finder-folder` once per path argument with `A4D_HARNESS_GOTO_PATH` set, copies each remote run directory to `dist/logs/debian13-vm/` and classifies it as `assert` (LinkBinding `_linkedBinding != this`), `timeout` (status 124) or `other`. Records Finder status, host thermal states and the stock dyld mtime check in a timestamped TSV beside the logs. |
| [`finder-cache-paths.py`](finder-cache-paths.py) | Lists image paths after checking the local Big Sur cache UUID. |
| [`host-thermal.sh`](host-thermal.sh) | The one script for host thermals: Foundation thermal state, OS thermal pressure, `pmset` CPU limits, Low Power Mode, power source and load. `--state`, `--level`, `--watch` and `--wait` (exponential backoff with a timeout, only while `serious` or `critical`) cover scripted use. Needs no sudo. |
| [`vm-test.sh`](vm-test.sh) | Runs the `just vm-test` modes (`paired`, `calculator`, `layout-de`, `direct`, `finder`, `finder-folder`, `finder-browse`, `menus`, `dock`, `lifecycle`, `bundles`, `db`, `icons`, `suite`, `drm-smoke`, `sddm-session`, and `apple-*` aliases) from the Mac. Defaults to Apple's `launchservicesd` (`A4D_HARNESS_LSD=apple`); set `A4D_HARNESS_LSD=rust` for the Rust fallback. `sddm-session` installs the SDDM session files, then runs the greeter round trip (see [SDDM session](#sddm-session)). `A4D_HARNESS_BACKEND=drm` and `A4D_HARNESS_VT` in the Mac environment are forwarded to the runner (for example `A4D_HARNESS_BACKEND=drm just vm-test calculator`). `dock` forces the DRM backend and also forwards `A4D_HARNESS_DOCK_TIMEOUT`. Streams Foundation thermal states every three seconds over the test SSH connection. |
| [`test-apple-lifecycle.sh`](test-apple-lifecycle.sh) | Offline Bash 5 checks for stale registrations, duplicates, unexpected PIDs and the front app. |
| [`test-readiness.sh`](test-readiness.sh) | Offline Bash 5 checks for deadline changes, missing telemetry and stale or unrelated frames. |
| [`test-sddm-session.sh`](test-sddm-session.sh) | Offline checks of the SDDM session files: `bash -n`, shellcheck when installed, the desktop file keys, and the launcher against a fake windowserver and fake `darling` in a temp work dir (environment `LIBSEAT_BACKEND=logind`, `--backend drm`, socket and screenshot dir, unset `DISPLAY`/`WAYLAND_DISPLAY`, `session.log`, `current` symlink, SIGTERM forwarding, `darling shutdown`, socket removal, exit status, refusal while another windowserver is live). Also runs under the macOS `/bin/bash` 3.2. |
| [`test-input.sh`](test-input.sh) | Offline checks of the input helper. [`test-input.py`](test-input.py) tests point, key code and log parsing, calibration and the target-to-abs mapping. The shell part runs `aqua_input` against stub commands (success, slow exit after delivery, hang, failure). Also runs `bash -n` on the changed runners and `shellcheck` when installed. Uses `timeout` or `gtimeout`. |
| [`test-dsmos.sh`](test-dsmos.sh) | Offline checks of the mldr DSMOS decryption (patch `0002`): builds the patch's `dsmos.c` and Blowfish sources with [`test-dsmos.c`](test-dsmos.c), checks that a missing, 63-byte and case-flipped key are rejected and the `.env` `DARLING_DSMOS_KEY` passes the key check, then decrypts two pages of the local Finder. The key is never printed. |
| [`vm-stage-dsmos-key.sh`](vm-stage-dsmos-key.sh) | Writes `DARLING_DSMOS_KEY` from `.env` to `~/aqua4darling-work/secrets/dsmos-key` on the VM (mode 0600, over stdin). Only `aqua-vm-finder.sh` reads it. |
| [`vm-ssh.sh`](vm-ssh.sh) | Runs a command on the VM: `harness/vm-ssh.sh 'uname -a'`. |
| [`vm-scp.sh`](vm-scp.sh) | Copies to or from the VM. Prefix remote paths with `vm:`, for example `harness/vm-scp.sh -r 'vm:aqua4darling-work/logs/<run>/*' /tmp/run/`. |
| [`vm-stage.sh`](vm-stage.sh) | Builds and stages Apple `launchservicesd` artifacts via [`build-apple-lsd.sh`](build-apple-lsd.sh) (unless `A4D_HARNESS_LSD=rust`), and copies the VM-side scripts and gdb command files below, the SDDM session launcher and desktop file (into `stage/sddm/`) and `vm-askpass.sh` to `~/aqua4darling-work/stage/`. |
| [`vm-askpass.sh`](vm-askpass.sh) | Prints the VM password. The host helpers use it for `ssh`. On the VM the scripts use it as `SUDO_ASKPASS`, because `sudo -n` has no cached ticket in a non-interactive session. |
| [`check-md-links.py`](check-md-links.py) | Reports broken local links and heading anchors in the repository's Markdown files: `python3 harness/check-md-links.py`. Run it before committing. |

## VM-side scripts (run on the VM from `~/aqua4darling-work/stage`)

Start them with `harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/<script>'` while KDE Wayland is active. Except for Finder, they use the isolated prefix `~/aqua4darling-work/prefix-calculator-vm` and compare the stock dyld mtime before and after. Logs go to `~/aqua4darling-work/logs/<name>-<timestamp>.*/`. Copy the evidence you keep to [`dist/logs/debian13-vm/`](../dist/logs/debian13-vm/). During VM runs keep the Mac cursor outside the VM window: the QEMU USB Tablet moves the guest pointer. The pointer helper re-verifies the position before each press and retries.

| Script | Purpose |
| --- | --- |
| [`aqua-vm-finder-services.sh`](aqua-vm-finder-services.sh) | Checks IOKit registrations in the idle Finder prefix. Requires a working IOSurfaceRoot control and records AppleSMC and DSMOS service matches. |
| [`aqua-vm-apple-lsd.sh`](aqua-vm-apple-lsd.sh) | Runs Big Sur launchservicesd with an empty RunningBoard library and [shim](apple-lsd-shim.c) for the audit session, async replies, foreground registration and request trace. Stage the files listed in the header and the current SkyLight in `stage/apple-lsd/`, then run `just vm-stage`. Use `just vm-test apple-calculator` or `apple-paired` for the Calculator prefix copy. Use `A4D_HARNESS_BACKEND=drm just vm-test apple-finder-browse`, `just vm-test apple-menus` or `just vm-test apple-dock` for the Finder prefix copy. Each copy is made once from its idle control. See [results](../HANDOFF.md#apples-launchservicesd-on-the-debian-13-vm). |
| [`aqua-vm-apple-suite.py`](aqua-vm-apple-suite.py) | After `A4D_HARNESS_BACKEND=drm just vm-test apple-suite`, run `python3 stage/aqua-vm-apple-suite.py logs/startup-suite.XXXXXX` from the VM work directory with the printed summary name. Checks first attempts, the daemon trace, DRM restoration and dyld timestamps, then saves the summary, a frame manifest and one copy of each distinct screenshot for visual review. |
| [`aqua-vm-dock-events.py`](aqua-vm-dock-events.py) | On the guest, run `python3 stage/aqua-vm-dock-events.py logs/dock-YYYYMMDD-HHMMSS.XXXXXX` from the VM work directory after the Apple lifecycle test, before log rotation. Checks that Dock received one Creation, Ready and Death callback for every tested bundle, PID and ASN. |
| [`aqua-vm-lifecycle.sh`](aqua-vm-lifecycle.sh) | `just vm-test apple-lifecycle` runs inside the Apple Dock diagnostic on DRM for up to 540 seconds. Keeps the same Dock, compositor and daemon, checks TextEdit and Calculator focus, quits Calculator normally, kills only the second test Calculator by pidfd, then runs 20 more normal cycles. Compares each live application list against window PIDs, checks fresh ASNs and records daemon RSS, thread and descriptor counts. Compare `baseline.png` with `settled.png` ten seconds after the last quit. The script checks the application list and leaves visual review of the shelf to the operator. `just vm-test apple-bundles` compares three cycles (quit, forced exit, quit) with the same staged apps copied into `/System/Applications` in the isolated Finder prefix. These copies persist, and a mismatch with the staged originals stops the run. |
| [`build-apple-db.sh`](build-apple-db.sh) | Stages the Intel slice of `usr/libexec/lsd`, its system job, [database shim](apple-db-shim.m) and [read-only bundle lookup](apple-db-query.m). Pass the extracted Big Sur root as the first argument. |
| [`aqua-vm-db.gdb`](aqua-vm-db.gdb) | Optional registration and CSStore trace for 20G1443 at its pinned cache address and the configured VM kernel library. Attach early during a fresh seed with `timeout -k 2 16 sudo gdb -q -nx -batch -p "$lsd_host_pid" -x stage/aqua-vm-db.gdb`. It detaches after replacement. |
| [`aqua-vm-check-db.sh`](aqua-vm-check-db.sh) | Checks a completed `apple-db` run for a single database daemon startup, a Dock database load, save errors, aborts and registration failures for the two staged apps. The Dock runner calls this after shutdown. Replay with `bash stage/aqua-vm-check-db.sh logs/<run>` on the VM. |
| `apple-db` | Runs the three-cycle `apple-bundles` comparison with Big Sur's database daemon in a separate Finder copy (`prefix-apple-db`). After the Apple lifecycle prerequisites, run `harness/build-apple-db.sh media/lsd-probe/out/20G1443__MacOS`, `just vm-stage` and `just vm-test apple-db`. The shim retries a failed test store replacement with rename on ENOSYS in lsd only. In lsd, Dock and the lookup probe, it checks local directory permissions when FSNode fails to read either verified app directory or its metadata. This models self access only in the test prefix. After both apps quit, a separate client checks their URLs in `db-query.log`. Inspect `apple-db.stderr`, `db-trace.log` and shelf screenshots separately from the process list. |
| [`build-apple-icons.sh`](build-apple-icons.sh) | After a successful `apple-db` run, stage the Intel IconServices binaries, user agent and system store plists, sandbox profiles, [service shim](apple-icons-shim.c) and [Dock cache lookup](apple-icons-cache.c) with `harness/build-apple-icons.sh media/icons/out/20G1443__MacOS`. Extract from the local Big Sur OTA with `ipsw ota extract "$ZIP" --pattern '/(com[.]apple[.]iconservices[.])?iconservices[a-z]+([.]plist)?$' --confirm --output media/icons/out`. Repeat with pattern '/Sandbox/Profiles/(com[.]apple[.]iconservices[a-z]+\|system)[.]sb$'. |
| [`aqua-vm-icons.sh`](aqua-vm-icons.sh) | `just vm-stage` then `just vm-test apple-icons` repeats the DRM database comparison with Big Sur's IconServices jobs. It copies the idle database prefix once to `prefix-apple-icons`, excluding old logs. Compare `icons.log`, each service's stderr and the baseline, calculator and settled screenshots. The store uses the default Darling identity. The user agent runs as the VM account `alp` in the system bootstrap. Both Dock and the agent use `/var/db/aqua-icon-cache/` if their user cache lookup returns EIO. The two jobs use Darling process state for unsupported sandbox setup. This does not enforce macOS policy. Use only in the test prefix. |
| [`aqua-vm-check-icons.sh`](aqua-vm-check-icons.sh) | Checks one start and service announcement per job, rejects crash signals and requires Dock cache hits for both bundles. Replay with `bash harness/aqua-vm-check-icons.sh <run>`. Inspect the screenshots for actual icons. |
| [`aqua-vm-finder.sh`](aqua-vm-finder.sh) | Requires the staged DSMOS key and passes it to Finder only. Checks the Finder executable hash, creates a test folder and launches Finder for up to 45 seconds in `prefix-finder-diag`. Captures the first 1280×800 flush with Spectacle and attempts another screenshot and stack sample if still running after 20 seconds. With `A4D_HARNESS_BACKEND=drm` it runs on the DRM backend on a spare VT: screenshots come from the compositor, no KDE maximize or shortcut blocking. |
| [`aqua-vm-dock.sh`](aqua-vm-dock.sh) | `just vm-test dock`: bounded Dock startup diagnostic on the DRM backend in the shared `prefix-finder-diag` (needs the staged DSMOS key and `dock-images.txt`). Checks the Dock hash, runs Dock for `A4D_HARNESS_DOCK_TIMEOUT` seconds (default 45), saves `dock-first` (first flush) and `dock` plus a gdb stack sample at 20 s, and prints `Dock status=` and `DOCK_WINDOWS creates= flushes= titles=`. Status 124 (timeout) is the expected result for a healthy agent. |
| [`aqua-vm-finder-images.sh`](aqua-vm-finder-images.sh) | Runs up to 16 Finder probes, appending one cache-verified missing image per retry to the staged Finder list. Set `A4D_HARNESS_IMAGES_APP=dock` to probe `aqua-vm-dock.sh` and extend `dock-images.txt` instead. A missing SkyLight symbol stops the loop with a message, because SkyLight must stay our overlay. Set `A4D_HARNESS_FINDER_BINDINGS=1` to include framework symbol errors as described below. |
| [`aqua-vm-paired-iokitd.sh`](aqua-vm-paired-iokitd.sh) | Runs the full paired TextEdit and Calculator workflow: typing, resize, close, and Calculator arithmetic afterward. It installs `stage/iokitd-patched` into the prefix and uses no IOSurface limit override. See [checkpoint 37](../HANDOFF.md#iosurfaceroot-service-wait-on-the-debian-13-vm). |
| [`aqua-vm-input.py`](aqua-vm-input.py) | uinput helper (stdlib Python, run as `sudo -A /usr/bin/python3 -I`). `keys CODE...` types evdev codes. `mouse LOG POINT...` clicks or drags with an absolute pointer: it calibrates abs to compositor pixels from the compositor's `pointer at X,Y` log lines, and re-verifies and corrects the position before each press (up to 3 moves, else exit 3). `park FX,FY` puts the pointer at screen fractions. Prints timestamped `input[...]` status lines, bounds device teardown to 3 s and exits with `os._exit`. Exit codes: 2 usage, 3 pointer position, 4 deadline, 5 teardown timeout before delivery. The compositor window must be maximized. The "maximized" assumption applies to the winit backend only; on the DRM backend the desktop is fixed at 1280x800 and the same compositor coordinates apply. |
| [`aqua-vm-input.sh`](aqua-vm-input.sh) | Sourced by the runners. `aqua_input LIMIT SUBCOMMAND ARGS...` runs the helper under `timeout -k 2`. If the timeout kills it after it printed a `delivered` line, it prints `INPUT_HELPER_SLOW_EXIT` and succeeds. Needs `$stage`; output files go to `$aqua_input_dir` (default `$logs`). |
| [`aqua-vm-vt-roundtrip.sh`](aqua-vm-vt-roundtrip.sh) | `VT...` (for example `2 8`). Checks that KDE on tty1 survives a VT round trip without our compositor: keeps one uinput absolute pointer alive across the switches, reads KWin's cursor through a KWin script, logs the DRM debugfs client list and takes a Spectacle screenshot after each return to tty1. Restores tty1 on exit. Logs go to `~/aqua4darling-work/logs/vt-roundtrip-*`. |
| [`aqua-vm-drm-smoke.sh`](aqua-vm-drm-smoke.sh) | Bare-compositor smoke of `a4d-windowserver --backend drm` on vt8 (`A4D_HARNESS_VT`), run with `just vm-test drm-smoke`. Starts the staged `~/aqua4darling-work/bin/a4d-windowserver`, saves DRM debugfs state, runs the test window, takes desktop and output screenshots, clicks and types through the uinput helper, does a `chvt 1`/`chvt 8` round trip and a Ctrl+Alt+F1 round trip, then restores tty1 and compares the stock dyld mtime. Logs and PNGs go to `~/aqua4darling-work/logs/drm-smoke-*`. |
| [`aqua-vm-vt.sh`](aqua-vm-vt.sh) | Sourced by DRM runners. `aqua_vt_enter VT PIDFILE` checks seatd, tty1 and a free VT (refuses 1 and 2), starts a detached watchdog (`A4D_HARNESS_VT_DEADLINE`, default 600 s) and switches. `aqua_vt_restore` (install as the EXIT trap) stops the compositor, returns to tty1, logs the KDE session state, stops the watchdog and prints `VT_RESTORE_FAILED` on failure. |
| [`aqua-vm-screenshot.py`](aqua-vm-screenshot.py) | `SOCKET NAME [--cursor] [--output] [--timeout S]`. Sends `OP_SCREENSHOT` and waits for the reply. The PNG is written into the compositor's `--screenshot-dir`. `--output` captures the scanout buffer with letterbox (drm backend only). |
| [`aqua-vm-test-window.py`](aqua-vm-test-window.py) | `SOCKET [--seconds S] [--log FILE]`. Synthetic IPC client: a 320x200 four-quadrant window at (200,150) titled "A4D Test" that logs received pointer, key and activation messages with timestamps. |
| [`aqua-vm-backend.sh`](aqua-vm-backend.sh) | Sourced by the native and Finder runners. `A4D_HARNESS_BACKEND` (`winit` default, or `drm`) selects the compositor: `aqua_backend_enter`/`aqua_backend_exec`/`aqua_backend_restore` start it on the spare VT (`A4D_HARNESS_VT`, default 8) through [`aqua-vm-vt.sh`](aqua-vm-vt.sh) or as today, `aqua_snap SOCKET RELPATH [LIMIT]` takes the screenshot (Spectacle on winit, `OP_SCREENSHOT` desktop mode on drm) and `aqua_backend_maximize` skips the KDE maximize on drm. [`test-backend.sh`](test-backend.sh) checks it offline with stub commands. |
| [`aqua4darling-session.sh`](aqua4darling-session.sh) | The SDDM session launcher, installed as `/usr/local/bin/aqua4darling-session`. Runs as the user in the logind session SDDM created and needs no environment. Starts `a4d-windowserver --backend drm` on the 1280x800 desktop with `LIBSEAT_BACKEND=logind` in the foreground, forwards TERM, HUP and INT, then runs `darling shutdown` for `$DPREFIX`, removes the socket and exits with the compositor's status. Logs to `~/aqua4darling-work/logs/session-<stamp>.XXXXXX/` (`session.log`, `wayland.log`, `windowserver.log`, screenshots), linked from `~/aqua4darling-work/session/current`. Socket: `~/aqua4darling-work/session/windowserver.sock`. |
| [`sddm/aqua4darling.desktop`](sddm/aqua4darling.desktop) | The Wayland session entry, installed to `/usr/local/share/wayland-sessions/`. |
| [`sddm/aqua4darling-sddm.conf`](sddm/aqua4darling-sddm.conf) | SDDM drop-in with `[Users] ReuseSession=false`, installed to `/etc/sddm.conf.d/aqua4darling.conf`. |
| [`aqua-vm-sddm-session.sh`](aqua-vm-sddm-session.sh) | `install`, `uninstall` and `check` for the SDDM session. `check` is the automated greeter round trip described under [SDDM session](#sddm-session). Logs go to `~/aqua4darling-work/logs/sddm-session-*`. |
| [`aqua-vm-session-app.sh`](aqua-vm-session-app.sh) | `calculator`. Launches Calculator into the running SDDM session (same launch environment as the native runner), waits for its full window and prints `APP=... PID=... WID=... POS=x,y`. Fails if no session windowserver is live. Add Finder and Dock cases to `app_config`. |
| [`aqua-vm-apps.sh`](aqua-vm-apps.sh) | Shares TextEdit and Calculator image lists and launch settings between the native and menus runners. |
| [`aqua-vm-menus.sh`](aqua-vm-menus.sh) | `just vm-test menus` uses DRM on the spare VT. Both `finder-browse` and `menus` pass `-ApplePersistenceIgnoreState YES` to keep a restored window from covering the iCloud warning. The Finder runner opens FinderTest, then this helper launches TextEdit and Calculator in the same prefix and checks focus across overlapping windows. Requires ImageMagick `convert` on the VM. The runner opens Calculator View (Scientific and Basic), Finder View (List and Icons) and TextEdit Edit (Undo Typing) with separate title and item clicks. It checks popup ordering and dismissal, saves each open menu, and checks menu ownership and result pixels after selection. It closes TextEdit with the pointer, checks Calculator activation before any key, then appends 7 to 6 without a click. The three apps select Big Sur libFosl_dynamic for CoreImage. Use the same rebuilt SkyLight in the Finder prefix and stage/native-events, and the same compositor in bin and stage/native-events. For a mismatch inspect the named PNG and compare `wayland.log` and `launchservicesd.log` before changing the expected hashes. |
| [`aqua-vm-readiness.sh`](aqua-vm-readiness.sh) | Sourced by the native and menus runners. Matches new windows by Darwin PID and window ID and extends startup deadlines when host pressure rises. |
| [`aqua-vm-startup-suite.sh`](aqua-vm-startup-suite.sh) | Runs ten standalone, ten paired, one German and one direct control on the configured VM (`suite` for Rust, `apple-suite` for Apple) with `A4D_HARNESS_ATTEMPTS=1`. Stops at the first failed command. The printed summary links each control to its run directory. Inspect the PNGs before counting passes. |
| [`aqua-vm-native-events.sh`](aqua-vm-native-events.sh) | Paired TextEdit and Calculator workflow on the native SkyLight event path (`A4D_SKYLIGHT_EVENT_PATH`, default `native`) with the `stage/native-events/` SkyLight, launchservicesd, and compositor installed (prior files backed up once to `backup-pre-native-events/`), the compositor keyboard layout set by `A4D_WINDOWSERVER_KEYBOARD_LAYOUT`, and launchservicesd log lines copied to the run logs. `A4D_HARNESS_MODE=layout-de` runs TextEdit alone with the `de` layout and types `qwertz` keys plus shift+2. `A4D_HARNESS_MODE=calculator` runs the standalone Calculator control. Each launch writes app, SkyLight and window logs in its own numbered directory. The runner captures a slow startup after 12 seconds and waits for the full frame before sampling and retrying. The startup budget is 35 seconds for nominal or unavailable readings, 45 for fair, 60 for serious and 90 for critical. Cooling only shortens the next launch. Direct guest commands lack host telemetry. Set `A4D_HARNESS_ATTEMPTS=1` to disable retries. For side-by-side tests set `DPREFIX`, `A4D_HARNESS_NATIVE_EVENTS_ARTIFACTS`, `A4D_HARNESS_WINDOWSERVER_BIN`, and `A4D_HARNESS_NATIVE_EVENTS_BACKUP` to the isolated test paths. With `A4D_HARNESS_BACKEND=drm` it runs on the DRM backend on a spare VT (screenshots from the compositor, no KDE maximize) and restores tty1 on exit. |
| [`aqua-vm-iosurface-wait.sh`](aqua-vm-iosurface-wait.sh) | Starts TextEdit, then Calculator, without the override. If Calculator has not presented after 20 s, it samples `iokitd`, TextEdit, and Calculator with gdb, then kills TextEdit and waits for Calculator. To test stock `iokitd`, remove `usr/sbin/iokitd` from the prefix first. |
| [`aqua-vm-iosurface-service.sh`](aqua-vm-iosurface-service.sh) | Runs `stage/iosurface-service-probe`, built from [`iosurface_service_probe.c`](../dist/experiments/big-sur-cache/overlays-src/iosurface_service_probe.c), under the Big Sur cache. It reports each `IOSurfaceRoot` lookup's result and time and retries the dyld cache reservation failure. |
| [`aqua-vm-cache-reserve-stress.sh`](aqua-vm-cache-reserve-stress.sh) | Starts `/bin/echo` `COUNT` times (default 200) inside one `darling shell` with `DYLD_SHARED_REGION=private` and the Big Sur cache, and counts how often dyld fails to reserve the private shared cache region. The second argument labels the log in `~/aqua4darling-work/logs/`. It prints the installed `mldr` hash and the stock dyld mtime before and after. |
| [`aqua-vm-iokitd-stability.sh`](aqua-vm-iokitd-stability.sh) | Runs the service probe three times and prints the `iokitd` host PID after each run, to show whether `iokitd` restarts. Before the [`mldr` shared region patch](../patches/darling/0001-mldr-probe-private-shared-region.patch), a run could hit the dyld cache reservation failure and print no lookups. |
| [`aqua-vm-lock-sample.gdb`](aqua-vm-lock-sample.gdb) | gdb batch script for a Darling host process. For every thread it prints registers, the Mach TLS owner, and a frame-pointer chain. Map the frames with `/proc/<pid>/maps` (the scripts save it) and resolve cache addresses with `ipsw dyld symaddr` or `a2s`. |
| [`aqua-vm-finder-binding.gdb`](aqua-vm-finder-binding.gdb) | Opt-in gdb trace of the pinned Intel Big Sur cache. Records Finder’s virtual item construction, icon binding and LaunchServices resolution. Stops tracing at the first self-link so Finder can proceed to its normal assertion. |

Binaries the scripts expect in `~/aqua4darling-work/stage/` are not in this directory: `iokitd-patched` (from the `aqua4darling-build` volume, `src/external/iokitd/iokitd`), `iosurface-service-probe`, and `libaqua-app-metadata-test.dylib`.

## SDDM session

The `aqua4darling` session lets SDDM start `a4d-windowserver` on a real VT as a logind session, replacing the manual vt8 runs.

- Install: `just vm-stage`, then `harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/aqua-vm-sddm-session.sh install'` (idempotent, uses sudo, installs the launcher, the desktop file and the SDDM conf, and prints their sha256). `uninstall` removes them.
- One-time SDDM restart: SDDM's default `ReuseSession=true` re-activates the user's running KDE session instead of starting the selected session. The conf sets `ReuseSession=false`, but SDDM reads it only at start. `install` prints a note when the running daemon is older than the conf, and `check` fails step a until SDDM is restarted (this ends graphical sessions). The scripts never restart SDDM. Side effect: logging in again as the same user from a greeter now opens a new session instead of returning to the existing one. The KDE lock screen is unaffected.
- Automated check: `just vm-test sddm-session` (installs, then runs `check`). `check` needs KDE active on tty1, calls `SwitchToGreeter` so a new greeter starts without ending KDE, preselects the session in `/var/lib/sddm/state.conf` (restored on exit), types the password through uinput, waits for the logind session and the compositor, runs Calculator `2 + 3 =`, logs out with Ctrl+Alt+Backspace, and returns to KDE. It prints PASS, FAIL or SKIP for steps a to h. Inspect `greeter.png`, `calculator.png`, `calculator-output.png` and `greeter-after-logout.png` in the run directory.
- Manual login: switch to the greeter (`busctl --system call org.freedesktop.DisplayManager /org/freedesktop/DisplayManager/Seat0 org.freedesktop.DisplayManager.Seat SwitchToGreeter`), pick `aqua4darling` in the session menu and log in. From a second SSH shell, launch an app with `bash ~/aqua4darling-work/stage/aqua-vm-session-app.sh calculator`.
- Logout: Ctrl+Alt+Backspace in the compositor, which returns SDDM to the greeter. Switch back to KDE with `loginctl activate <id>` or `chvt 1`.
- Logs: `~/aqua4darling-work/session/current/` (`session.log`, `wayland.log`, `windowserver.log`, per-app directories).

## Finder diagnostic setup

With the configured Calculator prefix idle, run these commands once from the Mac. The new directory must be absent. Copy the prefix without the stale top-level PID and socket, then populate its empty Finder bundle from local media.

```sh
just vm-stage
harness/vm-ssh.sh 'cd aqua4darling-work && mkdir prefix-finder-diag && cp -a prefix-calculator-vm/{[A-Z]*,[a-z]*} prefix-finder-diag/'
COPYFILE_DISABLE=1 tar --no-xattrs -C media/20G1443/root/System/Library/CoreServices -czf /private/tmp/a4d-finder-20G1443.tgz Finder.app
harness/vm-scp.sh /private/tmp/a4d-finder-20G1443.tgz vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'cd aqua4darling-work && tar -xzf stage/a4d-finder-20G1443.tgz -C prefix-finder-diag/System/Library/CoreServices'
```

To reproduce the latest selection, stage the [Finder list](../dist/experiments/big-sur-cache/finder-images.txt) and its separate compatibility overlay in the idle diagnostic prefix.

```sh
harness/build-finder-compat.sh
harness/vm-scp.sh dist/experiments/big-sur-cache/overlays/finder/libsystem_eligibility.dylib vm:aqua4darling-work/prefix-finder-diag/usr/lib/system/
harness/vm-scp.sh dist/experiments/big-sur-cache/finder-images.txt dist/experiments/big-sur-cache/overlays/finder/freadlink-probe vm:aqua4darling-work/stage/
```

The diagnostic prefix does not follow later changes to the Calculator prefix. When you restage SkyLight, launchservicesd or another overlay in `prefix-calculator-vm`, copy it into `prefix-finder-diag` too. Checkpoint 66 found Finder running a stale SkyLight that never reached the compositor.

Run `just vm-test finder` from the Mac for a bounded launch with host thermal samples. After boot the runner copies the same staged [SystemVersion.plist](../dist/experiments/big-sur-cache/overlays-src/SystemVersion.plist) as the native controls. It checks `sw_vers` for 11.7.11 and 20G1443 before launching Finder. The diagnostic exits with Finder’s status, including 124 at the timeout.

Before boot the runner prepares a real `System/Volumes/Data` directory in the Finder prefix. Its relative links forward standard top-level paths to the merged Darling root. The runner reuses matching links and stops on a conflicting entry. The guest verifies that `Alpha.txt`, `Bravo.txt` and `Subfolder` resolve to the same entries through both paths and records the check in `setup.log`. Set `A4D_HARNESS_FINDER_DATA_MAPPING=0` when invoking the VM script directly to skip preparation and verification. Existing mappings stay in place.

The Finder runner also stages the stock `com.apple.FileCoordination.plist` in the isolated prefix before launchd starts, with only `com.apple.ProgressReporting` removed from `MachServices`. It checks every remaining plist entry with Python and records the verification in `setup.log`. A matching prefix copy is reused.

The command sets `A4D_HARNESS_CHECK_FREADLINK=1`. This tests regular files, truncated and full targets, unlinked symlinks and invalid descriptors. Invoke the VM script directly without `A4D_HARNESS_CHECK_FREADLINK` to skip that test. The runner uses AppKit, RemoteViewServices, the Calculator boundary file and optional `stage/finder-images.txt`. The folder path is a command-line argument. Inspect the results before assuming Finder opened it.

For the icon resource experiment on an idle Finder prefix, extract the resources on the Mac and copy only the three resource trees. Existing files are preserved. Keep the extracted Apple data under gitignored media.

```bash
harness/extract-finder-icons.sh
set -o pipefail
COPYFILE_DISABLE=1 tar --no-xattrs --no-fflags -C media/20G1443/finder-icons/20G1443__MacOS/System/Library -cf - CoreServices/CoreTypes.bundle PrivateFrameworks/Icon{Foundation,Services}.framework | harness/vm-ssh.sh 'set -e
cd aqua4darling-work/prefix-finder-diag/System/Library
tar --skip-old-files -xf -
for f in PrivateFrameworks/Icon{Foundation,Services}.framework; do
  test -L "$f/Versions/Current" || ln -s A "$f/Versions/Current"
  test -L "$f/Resources" || ln -s Versions/Current/Resources "$f/Resources"
  test -s "$f/Resources/Info.plist"
done
find CoreServices/CoreTypes.bundle -name "*.icns" -size +0c | wc -l
sha256sum CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns PrivateFrameworks/IconFoundation.framework/Resources/Assets.car'
```

Run `harness/extract-finder-icons.sh --glyphs` on the Mac to extract the two Big Sur glyph bundles into `media/20G1443/finder-icons/20G1443__MacOS/System/Library/CoreServices/`. The extractor checks each bundle for a nonempty `Assets.car`.

```bash
set -o pipefail
COPYFILE_DISABLE=1 tar --no-xattrs --no-fflags -C media/20G1443/finder-icons/20G1443__MacOS/System/Library/CoreServices -cf - CoreGlyphs{,Private}.bundle | harness/vm-ssh.sh 'set -e
cd aqua4darling-work/prefix-finder-diag/System/Library/CoreServices
tar --skip-old-files -xf -
for bundle in CoreGlyphs.bundle CoreGlyphsPrivate.bundle; do
  test -n "$(find "$bundle" -name Assets.car -type f -size +0c -print)"
done'
```

Use `just vm-test finder-folder` after staging the resources. This opt-in test uses the existing mouse and US keyboard helpers. It recognizes the observed iCloud alert geometry, clicks OK, waits for that window to close, sends Command-Shift-G and waits for the Go to Folder title. It enters `/Users/alp/FinderTest`, captures `go-to-folder.png` and presses Return. Check the screenshot, subsequent window events and `app.log` before counting the folder as open. Set `A4D_HARNESS_GOTO_PATH` to type another path (it must start with `/` and use only letters, digits and `/._ -`), for example `A4D_HARNESS_GOTO_PATH=/ just vm-test finder-folder`. The runner takes `after-return.png` three seconds after Return if Finder is still alive. A status of 124 only means the bounded launcher timed out.

After `just vm-stage`, run `A4D_HARNESS_FINDER_BINDING_TRACE=1 just vm-test finder-folder` for the virtual item and URL trace in `binding-trace.log`. This requires gdb with Python on the VM. The runner waits for the debugger to verify the pinned cache and install breakpoints before it presses Return. The debugger records up to 64 ordinary hits per breakpoint, captures a stack on self-link and detaches. The debugger session has a 20-second deadline. Correlate the item, icon binding and resolution using the pointers and thread IDs in the log. Supported CFURL and CFString layouts produce text alongside bounded raw memory reads.

Run `just vm-test finder-browse` for the 135-second browse sequence. This mode captures the folder, clicks Alpha at the observed compositor coordinates `379,208`, captures the selection, presses Right and captures again. Set `A4D_HARNESS_FINDER_ALPHA_POINT=x,y` if `Alpha.txt` moves in `browse-folder.png`, or `A4D_HARNESS_FINDER_BROWSE_ARROW=down` for a vertical layout. The runner selects Subfolder by typing `s`, opens it with Command-O, then uses Command-[ to return and Command-Q to quit. It requires fresh window titles after both navigation commands. Inspect the five `browse-*.png` screenshots to confirm the visible contents and selections. Finder must exit cleanly within 12 seconds of Command-Q to complete a run. Run the sequence again to check relaunch.

KDE’s Activity Switcher uses Meta-Q. Browse mode blocks global KDE shortcuts just while it sends Command-Q, restores them immediately and records both D-Bus confirmations in `harness.log`.

When Finder remains alive after the input sequence, the runner saves frame pointers and the process mappings in `stack.log` and `maps.log`. In browse mode it checks for a fresh FinderTest title for another six seconds and collects `stack-late.log` and `maps-late.log` if the title still has not arrived. If Command-Q stalls, the runner saves the first sample after the 12-second quit wait and a second six seconds later if Finder is still alive.

For incremental discovery, stage the cache index and run the bounded helper. Preserve any new staged additions before replacing the list.

```sh
python3 harness/finder-cache-paths.py > /private/tmp/a4d-cache-paths
harness/vm-scp.sh /private/tmp/a4d-cache-paths vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/aqua-vm-finder-images.sh'
```

With `A4D_HARNESS_FINDER_BINDINGS=1`, the same 16-launch limit covers missing libraries and missing framework symbols. For a missing symbol the runner tries the framework dyld names under `Expected in`. For the specific NSError mismatch with CoreFoundation it tries the importing framework instead. Each addition must match a pinned cache path exactly. The runner stops on unrecognized paths, already selected images and non-framework symbol errors. Inspect the trace when a framework lives inside another framework in Big Sur, as QuickLookUI does inside Quartz.

```sh
harness/vm-ssh.sh 'A4D_HARNESS_FINDER_BINDINGS=1 A4D_HARNESS_CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder-images.sh'
```

### Finder initializer page check

After building the Finder overlays and staging the runner, use the separate crash tracer for a read-only comparison on SIGILL. The command below keeps the usual crash tracer installed in the prefix.

```sh
harness/vm-scp.sh dist/experiments/big-sur-cache/overlays/finder/libfinder-page-trace.dylib vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'A4D_HARNESS_CHECK_FINDER_PAGE=1 A4D_HARNESS_CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh'
```

Find `[finder_page]` in the run’s `app.log`. The offsets apply only to the SHA-256-checked 20G1443 universal Finder. The tracer reads the disk page at Intel slice offset `0x4000` plus `0x16e000` during initialization. On SIGILL within that page it counts differing bytes and prints the two bytes at page offset `0x138`. A zero count means the entire mapped page matches the file. A missing report is inconclusive.

Without a fault the tracer also prints one line from its constructor, after the loader mapped the page and before Finder's initializers: `[finder_page] init page=<address> differences=<n> bytes135=<16 hex digits>`. With the `mldr` that decrypts protected segments, expect `differences` above zero and `bytes135=554889e5415653e8`. Zero differences means the page is still the file's bytes.

### Finder service check

With the diagnostic prefix idle and the Finder image list staged, run the following on the Mac.

```sh
harness/build-finder-compat.sh
harness/vm-scp.sh harness/aqua-vm-finder-services.sh dist/experiments/big-sur-cache/overlays/finder/finder-services-probe vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/aqua-vm-finder-services.sh'
```

The [probe](../dist/experiments/big-sur-cache/overlays-src/finder_services_probe.c) only queries service registration. It exits successfully when the IOSurfaceRoot control matches. Inspect the two other results separately. Even positive matches would still require a functioning protected pager and a successful Finder launch.
