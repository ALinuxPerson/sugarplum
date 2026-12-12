# harness

Scripts that agents wrote while working and kept because they automate part of the workflow. Each one solved a concrete problem in a session. Add new ones here with a line in the tables below.

## Host-side helpers (run on the Mac)

They reach the Debian 13 development VM at `127.0.0.1:2222` with the login from [`AGENTS.md`](../AGENTS.md). Password login goes through `SSH_ASKPASS`, so no TTY or SSH key is needed.

| Script | Purpose |
| --- | --- |
| [`vm-test.sh`](vm-test.sh) | Runs the `just vm-test` modes (`paired`, `calculator`, `layout-de`, `direct`, `suite`) from the Mac. Streams Foundation thermal states every three seconds over the test SSH connection. |
| [`test-readiness.sh`](test-readiness.sh) | Offline Bash 5 checks for deadline changes, missing telemetry and stale or unrelated frames. |
| [`vm-ssh.sh`](vm-ssh.sh) | Runs a command on the VM: `harness/vm-ssh.sh 'uname -a'`. |
| [`vm-scp.sh`](vm-scp.sh) | Copies to or from the VM. Prefix remote paths with `vm:`, for example `harness/vm-scp.sh -r 'vm:aqua4darling-work/logs/<run>/*' /tmp/run/`. |
| [`vm-stage.sh`](vm-stage.sh) | Copies the VM-side scripts below, the gdb sampler, and `vm-askpass.sh` to `~/aqua4darling-work/stage/`. |
| [`vm-askpass.sh`](vm-askpass.sh) | Prints the VM password. The host helpers use it for `ssh`. On the VM the scripts use it as `SUDO_ASKPASS`, because `sudo -n` has no cached ticket in a non-interactive session. |
| [`check-md-links.py`](check-md-links.py) | Reports broken local links and heading anchors in the repository's Markdown files: `python3 harness/check-md-links.py`. Run it before committing. |

## VM-side scripts (run on the VM from `~/aqua4darling-work/stage`)

Start them with `harness/vm-ssh.sh 'bash ~/aqua4darling-work/stage/<script>'` while KDE Wayland is active. They use the isolated prefix `~/aqua4darling-work/prefix-calculator-vm` and compare the stock dyld mtime before and after. Logs go to `~/aqua4darling-work/logs/<name>-<timestamp>.*/`. Copy the evidence you keep to [`dist/logs/debian13-vm/`](../dist/logs/debian13-vm/).

| Script | Purpose |
| --- | --- |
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
