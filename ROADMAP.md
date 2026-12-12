# aqua4darling roadmap

**Goal** — Run unmodified Intel Big Sur 11.7.11 (`20G1443`) apps and desktop shell on Debian 13 x86_64 through Darling and Apple's frameworks. A user should be able to browse a folder in Finder, launch Calculator from the Dock, switch to TextEdit and back, and use the focused app's menus in one native Wayland session.

**Next action** — Capture a failed Calculator launch before the harness retries. Compare it with a successful launch of the same build. **Next new app** — Finder, opening one local folder.

This file owns priorities and completion criteria. [HANDOFF.md](HANDOFF.md) owns the VM setup, commands and dated evidence. The [feasibility analysis](docs/analysis/ANALYSIS.md) explains the original design choices. Update the status here when a checkpoint demonstrates the corresponding result.

## Milestones

| Order | Status | What counts as done |
| --- | --- | --- |
| 1. Apple apps on Wayland | Verified on the configured VM | [Calculator](HANDOFF.md#big-sur-calculator-on-the-debian-13-vm) displays `5` after `2 + 3 =`. [TextEdit and Calculator](HANDOFF.md#native-event-port-and-launchservices-notifications-on-the-debian-13-vm) share a compositor, accept input and switch menu bars with focus. |
| 2. Reliable startup | Current | Both controls pass repeatedly on the first launch. Every failed attempt leaves enough evidence to classify it. See the [acceptance test](#reliable-startup). |
| 3. Finder | Next | Open a local folder, show its actual contents, select with the pointer, navigate with the keyboard, quit and repeat after relaunch. |
| 4. Menus across apps | Planned | Switch among Finder, TextEdit and Calculator. Open a menu and invoke an observable action in each. Closing the focused window restores the correct owner and input target. |
| 5. Dock | Planned | Apple's Dock renders, launches Calculator, then reactivates the same running instance after focus moves to Finder. Verify window stacking, keyboard focus and menu ownership together. |
| 6. Desktop session | Planned | Start Finder and Dock together from a fresh session, complete the goal above, quit and restart cleanly. Then add SystemUIServer menu extras one at a time and evaluate ControlCenter last. |

The current server is [Smithay running nested on KDE Wayland](crates/windowserver/). [Rust SkyLight](crates/skylight/) sends window updates over a Unix socket with shared-memory pixels. [launchservicesd](crates/launchservicesd/) tracks application state. Keep this path through the shell milestones. Apple's WindowServer, X11/Xephyr, native Linux app integration, Spaces and Mission Control are outside the first session target.

## Reliable startup

[Checkpoint 47](HANDOFF.md#private-shared-cache-reservation-on-the-debian-13-vm) separates two failures. The patched loader had [zero reservation failures in 500 starts](dist/logs/debian13-vm/cache-reserve-patched-mldr-20261211.log). The [direct input run](dist/logs/debian13-vm/mldr-region-direct-harness-20261211.log) still timed out twice waiting for a `232×321` Calculator frame. The first two launches showed only the `326×215` display. The cause remains unknown.

1. **Capture each attempt.** The [runner](harness/aqua-vm-native-events.sh) allows five starts and searches a cumulative compositor log. Match new frames to the current attempt and window. Before terminating a timed-out process, save its screenshot, app and compositor logs, window sizes and a bounded thread sample if still alive.
2. **Compare the first divergence.** Check for a loader error, then compare window creation, resize, layer readback and flush order. Determine whether AppKit built the keypad and whether the compositor received it. Preserve the full-frame check and arithmetic test.
3. **Verify the fix.** Proposed acceptance is ten consecutive standalone and ten consecutive paired native runs with no retries, followed by one German layout and one direct run on the same build, also without retries. Record first-attempt counts separately from eventual passes. This is a regression threshold, not a guarantee.

### Regression checks

On the [configured VM](HANDOFF.md#active-runtime-workflow), stage rebuilt binaries and [required helpers](harness/README.md) before running `just vm-stage`. That recipe copies harness files only. Run `just vm-test` for the native pair. For other rows use the indicated setting in the VM command, for example `harness/vm-ssh.sh 'MODE=calculator bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh'`.

| Runner setting | Inspect the result |
| --- | --- |
| `MODE=calculator` | [Full keypad, Calculator menu and 5](dist/logs/debian13-vm/mldr-region-calculator-20261211.png) |
| Default native pair | Type in TextEdit, resize and close it, then [return to Calculator and get 5](dist/logs/debian13-vm/mldr-region-paired-calculator-return-20261211.png). |
| `MODE=layout-de` | TextEdit shows [German key mapping](dist/logs/debian13-vm/mldr-region-layout-de-typed-20261211.png), including `qwertz y"`. |
| `AQUA_EVENT_PATH=direct` | Complete the [same paired sequence](dist/logs/debian13-vm/mldr-region-direct-calculator-return-20261211.png) through the alternate input path. |

Keep the controls green at every milestone. Follow [AGENTS.md](AGENTS.md) for build checks, isolation and cleanup. Compare stock dyld mtime before and after every run. Save logs and screenshots in [VM evidence](dist/logs/debian13-vm/) and link them from the handoff. Keep Apple media local.

## Finder first experiment

The [extracted bundles](HANDOFF.md#extracted-big-sur-media) include Finder and Dock. Extraction establishes availability only. A diagnostic Finder launch can proceed while startup work continues.

1. Create a disposable local folder with known filenames and a subfolder. Use a separate test prefix based on the working configuration. Preserve the [Calculator image list](dist/experiments/big-sur-cache/calculator-boundary-selection.txt) and record Finder additions separately.
2. Launch Finder under a timeout. Record the last successful stage and first blocking dependency, from image loading through service registration, window creation, first visible contents and input. Save a trace or thread sample on failure.
3. Address one demonstrated dependency at a time. Verify private call signatures against the pinned cache, rerun Finder and the controls, then test relaunch. Defer desktop icons, search, cloud services and previews until a local folder works.

## Supporting work and when to prioritize it

| Trigger | Work |
| --- | --- |
| Rebuilding on a clean VM | Document or restore the missing staged input helpers and probe build steps. Verify the [startup metadata workaround](HANDOFF.md#paired-startup-lock-cycle-on-the-debian-13-vm) and [patched iokitd](HANDOFF.md#iosurfaceroot-service-wait-on-the-debian-13-vm) in a fresh prefix. Track removal of the probe separately. |
| Loader hardening or another reservation failure | Report exhausted retries. Evaluate retaining the reservation from `mldr` through dyld takeover using the [loader notes](HANDOFF.md#loader-follow-up). Repeat the 500-start stress test and all four controls. |
| Slow startup or incorrect app state | Time [command 110](HANDOFF.md#launchservices-command-110-on-the-debian-13-vm) before implementing Darling XPC shared memory and a live session page. Trace commands 200, 320, 370, 450 and 520 when a client needs their real replies. |
| Missing interaction or stalled drawing | Add wheel events for scrolling, investigate activation when focus tests fail, and sample the process-wide render lock on a stall. Require evidence of a cross-process rendering need before expanding beyond software readback. |
