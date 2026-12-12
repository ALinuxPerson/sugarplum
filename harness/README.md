# harness

Scripts that agents wrote while working and kept because they automate part of the workflow. Each one solved a concrete problem in a session. Add new ones here with a line in the tables below.

## Host-side helpers (run on the Mac)

They reach the Debian 13 development VM at `127.0.0.1:2222` with the login from [`AGENTS.md`](../AGENTS.md). Password login goes through `SSH_ASKPASS`, so no TTY or SSH key is needed.

| Script | Purpose |
| --- | --- |
| [`build-finder-compat.sh`](build-finder-compat.sh) | Builds the Intel Finder eligibility overlay with the XPC empty-array constructor and Linux x86_64 descriptor readlink wrapper. Checks both exports and the fixup format and builds the descriptor test, service probe and optional Finder page comparison tracer. Deploy only to the Darling Finder prefix. |
| [`finder-cache-paths.py`](finder-cache-paths.py) | Lists image paths after checking the local Big Sur cache UUID. |
| [`vm-test.sh`](vm-test.sh) | Runs the `just vm-test` modes (`paired`, `calculator`, `layout-de`, `direct`, `suite`) from the Mac. Streams Foundation thermal states every three seconds over the test SSH connection. |
| [`test-readiness.sh`](test-readiness.sh) | Offline Bash 5 checks for deadline changes, missing telemetry and stale or unrelated frames. |
| [`test-dsmos.sh`](test-dsmos.sh) | Offline checks of the mldr DSMOS decryption (patch `0002`): builds the patch's `dsmos.c` and Blowfish sources with [`test-dsmos.c`](test-dsmos.c), checks that a missing, 63-byte and case-flipped key are rejected and the `.env` `A4D_DSMOS_KEY` passes the key check, then decrypts two pages of the local Finder. The key is never printed. |
| [`vm-stage-dsmos-key.sh`](vm-stage-dsmos-key.sh) | Writes `A4D_DSMOS_KEY` from `.env` to `~/aqua4darling-work/secrets/dsmos-key` on the VM (mode 0600, over stdin). Only `aqua-vm-finder.sh` reads it. |
| [`vm-ssh.sh`](vm-ssh.sh) | Runs a command on the VM: `harness/vm-ssh.sh 'uname -a'`. |
| [`vm-scp.sh`](vm-scp.sh) | Copies to or from the VM. Prefix remote paths with `vm:`, for example `harness/vm-scp.sh -r 'vm:aqua4darling-work/logs/<run>/*' /tmp/run/`. |
| [`vm-stage.sh`](vm-stage.sh) | Copies the VM-side scripts below, the gdb sampler, and `vm-askpass.sh` to `~/aqua4darling-work/stage/`. |
| [`vm-askpass.sh`](vm-askpass.sh) | Prints the VM password. The host helpers use it for `ssh`. On the VM the scripts use it as `SUDO_ASKPASS`, because `sudo -n` has no cached ticket in a non-interactive session. |
| [`check-md-links.py`](check-md-links.py) | Reports broken local links and heading anchors in the repository's Markdown files: `python3 harness/check-md-links.py`. Run it before committing. |

## VM-side scripts (run on the VM from `~/aqua4darling-work/stage`)

Start them with `harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/<script>'` while KDE Wayland is active. Except for Finder, they use the isolated prefix `~/aqua4darling-work/prefix-calculator-vm` and compare the stock dyld mtime before and after. Logs go to `~/aqua4darling-work/logs/<name>-<timestamp>.*/`. Copy the evidence you keep to [`dist/logs/debian13-vm/`](../dist/logs/debian13-vm/).

| Script | Purpose |
| --- | --- |
| [`aqua-vm-finder-services.sh`](aqua-vm-finder-services.sh) | Checks IOKit registrations in the idle Finder prefix. Requires a working IOSurfaceRoot control and records AppleSMC and DSMOS service matches. |
| [`aqua-vm-finder.sh`](aqua-vm-finder.sh) | Requires the staged DSMOS key and passes it to Finder only. Checks the Finder executable hash, creates a test folder and launches Finder for up to 45 seconds in `prefix-finder-diag`. Captures a screenshot and attempts a stack sample if still running after 20 seconds. |
| [`aqua-vm-finder-images.sh`](aqua-vm-finder-images.sh) | Runs up to 16 Finder probes, appending one cache-verified missing image per retry to the staged Finder list. Set `FINDER_BINDINGS=1` to include framework symbol errors as described below. |
| [`aqua-vm-paired-iokitd.sh`](aqua-vm-paired-iokitd.sh) | Runs the full paired TextEdit and Calculator workflow: typing, resize, close, and Calculator arithmetic afterward. It installs `stage/iokitd-patched` into the prefix and uses no IOSurface limit override. See [checkpoint 37](../HANDOFF.md#iosurfaceroot-service-wait-on-the-debian-13-vm). |
| [`aqua-vm-readiness.sh`](aqua-vm-readiness.sh) | Sourced by the native runner. Matches new windows by Darwin PID and window ID and extends startup deadlines when host pressure rises. |
| [`aqua-vm-startup-suite.sh`](aqua-vm-startup-suite.sh) | Runs ten standalone, ten paired, one German and one direct control on the configured VM with `AQUA_ATTEMPTS=1`. Stops at the first failed command. The printed summary links each control to its run directory. Inspect the PNGs before counting passes. |
| [`aqua-vm-native-events.sh`](aqua-vm-native-events.sh) | Paired TextEdit and Calculator workflow on the native SkyLight event path (`AQUA_EVENT_PATH`, default `native`) with the `stage/native-events/` SkyLight, launchservicesd, and compositor installed (prior files backed up once to `backup-pre-native-events/`), the compositor keyboard layout set by `AQUA_KEYBOARD_LAYOUT`, and launchservicesd log lines copied to the run logs. `MODE=layout-de` runs TextEdit alone with the `de` layout and types `qwertz` keys plus shift+2. `MODE=calculator` runs the standalone Calculator control. Each launch writes app, SkyLight and window logs in its own numbered directory. The runner captures a slow startup after 12 seconds and waits for the full frame before sampling and retrying. The startup budget is 35 seconds for nominal or unavailable readings, 45 for fair, 60 for serious and 90 for critical. Cooling only shortens the next launch. Direct guest commands lack host telemetry. Set `AQUA_ATTEMPTS=1` to disable retries. For side-by-side tests set `DPREFIX`, `AQUA_NATIVE_EVENTS_ARTIFACTS`, `AQUA_WINDOWSERVER_BIN`, and `AQUA_NATIVE_EVENTS_BACKUP` to the isolated test paths. |
| [`aqua-vm-iosurface-wait.sh`](aqua-vm-iosurface-wait.sh) | Starts TextEdit, then Calculator, without the override. If Calculator has not presented after 20 s, it samples `iokitd`, TextEdit, and Calculator with gdb, then kills TextEdit and waits for Calculator. To test stock `iokitd`, remove `usr/sbin/iokitd` from the prefix first. |
| [`aqua-vm-iosurface-service.sh`](aqua-vm-iosurface-service.sh) | Runs `stage/iosurface-service-probe`, built from [`iosurface_service_probe.c`](../dist/experiments/big-sur-cache/overlays-src/iosurface_service_probe.c), under the Big Sur cache. It reports each `IOSurfaceRoot` lookup's result and time and retries the dyld cache reservation failure. |
| [`aqua-vm-cache-reserve-stress.sh`](aqua-vm-cache-reserve-stress.sh) | Starts `/bin/echo` `COUNT` times (default 200) inside one `darling shell` with `DYLD_SHARED_REGION=private` and the Big Sur cache, and counts how often dyld fails to reserve the private shared cache region. The second argument labels the log in `~/aqua4darling-work/logs/`. It prints the installed `mldr` hash and the stock dyld mtime before and after. |
| [`aqua-vm-iokitd-stability.sh`](aqua-vm-iokitd-stability.sh) | Runs the service probe three times and prints the `iokitd` host PID after each run, to show whether `iokitd` restarts. Before the [`mldr` shared region patch](../patches/darling/0001-mldr-probe-private-shared-region.patch), a run could hit the dyld cache reservation failure and print no lookups. |
| [`aqua-vm-lock-sample.gdb`](aqua-vm-lock-sample.gdb) | gdb batch script for a Darling host process. For every thread it prints registers, the Mach TLS owner, and a frame-pointer chain. Map the frames with `/proc/<pid>/maps` (the scripts save it) and resolve cache addresses with `ipsw dyld symaddr` or `a2s`. |

Binaries the scripts expect in `~/aqua4darling-work/stage/` are not in this directory: `iokitd-patched` (from the `aqua4darling-build` volume, `src/external/iokitd/iokitd`), `iosurface-service-probe`, `libaqua-app-metadata-test.dylib`, and the earlier input helpers `aqua-input.py` and `aqua-vm-paired-mouse.py`.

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

For a single probe run `harness/vm-ssh.sh 'CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh'`. This first tests regular files, truncated and full targets, unlinked symlinks and invalid descriptors. Omit `CHECK_FREADLINK` to skip that test. The runner uses AppKit, RemoteViewServices, the Calculator boundary file and optional `stage/finder-images.txt`. The folder path is a command-line argument. Inspect the results before assuming Finder opened it.

For incremental discovery, stage the cache index and run the bounded helper. Preserve any new staged additions before replacing the list.

```sh
python3 harness/finder-cache-paths.py > /private/tmp/a4d-cache-paths
harness/vm-scp.sh /private/tmp/a4d-cache-paths vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/aqua-vm-finder-images.sh'
```

With `FINDER_BINDINGS=1`, the same 16-launch limit covers missing libraries and missing framework symbols. For a missing symbol the runner tries the framework dyld names under `Expected in`. For the specific NSError mismatch with CoreFoundation it tries the importing framework instead. Each addition must match a pinned cache path exactly. The runner stops on unrecognized paths, already selected images and non-framework symbol errors. Inspect the trace when a framework lives inside another framework in Big Sur, as QuickLookUI does inside Quartz.

```sh
harness/vm-ssh.sh 'FINDER_BINDINGS=1 CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder-images.sh'
```

### Finder initializer page check

After building the Finder overlays and staging the runner, use the separate crash tracer for a read-only comparison on SIGILL. The command below keeps the usual crash tracer installed in the prefix.

```sh
harness/vm-scp.sh dist/experiments/big-sur-cache/overlays/finder/libfinder-page-trace.dylib vm:aqua4darling-work/stage/
harness/vm-ssh.sh 'CHECK_FINDER_PAGE=1 CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh'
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
