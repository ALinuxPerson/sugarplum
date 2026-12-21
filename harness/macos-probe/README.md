# macos-probe

A debug probe for the **Big Sur 11.7.11 (`20G1443`, Intel) reference VM** (`bigsur`, SIP and AMFI off). It shows how Apple's own apps and WindowServer behave (menu bar, events, windows) with far more control than DTrace or lldb. Two parts:

- `libsugarplum-trace.dylib` (C, CoreFoundation/CoreGraphics only): inserted into any app with `DYLD_INSERT_LIBRARIES`. It interposes every function Big Sur's SkyLight exports (`__DATA,__interpose`) and writes one JSON object per call to `<dir>/<procname>-<pid>.jsonl`.
- `SugarplumProbe.app` (Objective-C AppKit, bundle `org.sugarplum.probe`, not `LSUIElement`): serves JSON requests on a Unix socket and does the AppKit work on the main thread. `probectl.py` is its thin command-line client.

Both build with `-Wl,-no_fixup_chains` (so the tracer stays loadable under Darling's dyld later) and are ad-hoc signed. Nothing here touches the Debian VM.

## Workflow

```sh
harness/macos-probe/build.sh                      # dist/macos-probe/, otool checks included
harness/macos-probe/deploy.sh --vm bigsur         # copies to ~/sugarplum-probe/ in the guest
# in the guest (harness/vm/vm-ssh.sh --vm bigsur '...'); SUGARPLUM_HARNESS_SUDO_PASSWORD=... for sudo
cd ~/sugarplum-probe
./tcc.sh                                          # once per VM image (idempotent)
./launch.sh --relaunch SugarplumProbe.app         # prints the pid; started through `open`
./probectl.py ping
CALC=$(./launch.sh --trace --relaunch --backtrace 8 /System/Applications/Calculator.app)
./probectl.py activate-app --pid "$CALC"
./probectl.py post click 244 12                   # open Calculator's View menu
```

| Script | Purpose |
| --- | --- |
| [`build.sh`](build.sh) | Builds both parts into `dist/macos-probe/` (override with `SUGARPLUM_BUILD_PROBE_DIR`), runs `gen-trace-table.py` first, and fails unless `LC_DYLD_INFO_ONLY` is present, `LC_DYLD_CHAINED_FIXUPS` absent and the interpose section has one tuple per wrapper. |
| [`gen-trace-table.py`](gen-trace-table.py) | Writes the tracer's X-macro table (`dist/macos-probe/gen/trace-table.def`), see [Tracer](#tracer). |
| [`test.sh`](test.sh) | Offline test of the tracer on the Mac (x86_64 under Rosetta), see [Tracer](#tracer). |
| [`trace-diff.py`](trace-diff.py) | Compares two traces (Big Sur against Darling), see [Comparing two traces](#comparing-two-traces). |
| [`deploy.sh`](deploy.sh) | `scp`s the build to the Big Sur VM and re-signs it there. Exits 2 for any other VM. |
| [`launch.sh`](launch.sh) | Guest-side. `launch.sh [--trace] [--relaunch] [--direct] [--backtrace N] [--filter a,b] [--skip a,b] [--max-calls N] [--trace-dir D] [--env K=V] APP [-- args]`. `APP` is a `.app`, a Mach-O path or a bundle id. `launch.sh --launchd LABEL [--settle S]` traces a launchd agent and `launch.sh --launchd-env on|off` sets or clears the tracer in the launchd domain without a restart, see below. |
| [`tcc.sh`](tcc.sh) | Guest-side, sudo. Writes the four TCC grants for the bundle id with an `identifier "..."` code requirement (so rebuilt ad-hoc binaries keep working) and restarts `tccd`. |
| [`window-diff.py`](window-diff.py) | `window-diff.py A.json B.json [--onscreen] [--json]` (`--self-test` offline): compares the probe's `windows --all --detail` reply with the file our WindowServer writes for `OP_WINDOW_LIST` ([`sugarplum-vm-window-list.py`](../tests/sugarplum-vm-window-list.py)). Numbers are replaced by stacking ordinals (the probe's `z`; off-screen windows have no order and are left out of the inversions), windows are matched by title and size, and it prints level, `ordered_in`, `onscreen` and bounds differences, order inversions and unmatched windows. |
| [`ws-activation.d`](ws-activation.d) | Read-only DTrace pid probes on WindowServer's SkyLight (activation decision, front process, key focus; audit rows A-3 to A-5). `scenario.sh --ws-dtrace` substitutes `pid$target`, runs it as root and writes `ws-dtrace.txt`; every line starts with the wall-clock ms (`walltimestamp/1000000`) like `<scenario>-steps.log`, and a `ProcessSerialNumber` by value prints as `psn=hi:lo`. |
| [`ws-ordering.d`](ws-ordering.d) | Read-only DTrace pid probes on WindowServer's SkyLight for window ordering and transactions (audit rows O-1 to O-5): transaction commits (async, sync, coalescing), the `PKGTransaction*` order and level operations, `_XOrderWindow*`, `CGXOrderWindowList*`, `_XSetWindowLevel` and `_XOrderFrontConditionally`; lines are `<wall ms> <function> a0=.. a3=..` (raw hex registers), `ustack(6)` on `start_order_window` and `_CGXOrderFrontConditionally` (which also prints its return value). Run with `scenario.sh --ws-dtrace-script ws-ordering.d`. |
| [`key-translate.d`](key-translate.d) | DTrace on an app (audit K-1, #94): every `UCKeyTranslate` call (key, action, modifier state, keyboard type, options, dead state in and out, the first two characters returned, `ustack(8)`) and `SLEventKeyboardGetUnicodeString` (its maximum length), and at the end the call counts and the callers. Run with `scenario.sh --client-dtrace TextEdit --client-dtrace-script key-translate.d dead-key layout-key`; output in `client-dtrace-TextEdit.txt`. |
| [`client-transactions.d`](client-transactions.d) | DTrace on an app (audit O-3): remembers `SLSTransactionCreate` results, prints `SLSTransactionCommit` (sync flag, `ustack(6)`) and any `CFGetTypeID`, `CFEqual`, `CFHash` or `CFCopyDescription` on a remembered transaction (`ustack(8)`). Pointers are never forgotten (`CFRelease` does not show the last release), so after the first `release` line a hit may be another object at a reused address. `scenario.sh --client-dtrace APPNAME` writes `client-dtrace-APPNAME.txt`. |
| [`remote-scenario.sh`](remote-scenario.sh) | Mac side, the normal way to run scenarios: `remote-scenario.sh [--name NAME] [scenario.sh options] SCENARIO...` unlocks the guest screen (`vm-input.sh --vm bigsur unlock`), runs `scenario.sh --out ~/sugarplum-probe/scenarios/<NAME>` over ssh (the sudo password goes over ssh's stdin, never on a command line; exit 3 = locked, unlock and retry once), copies the output to `logs/vm/bigsur/scenarios-<date>/<NAME>/` and prints that path. |
| [`reset.sh`](reset.sh) | Guest-side, see [Reset](#reset). `reset.sh [--no-baseline] [--keep APP]... [--keep-traces] [--out DIR]`. |
| [`common.sh`](common.sh) | Sourced by `launch.sh`, `scenario.sh` and `reset.sh`: `as_root`, `gui_user_run`, `notification_center_restart`. |
| [`scenario.sh`](scenario.sh) | Guest-side scenario runner, see [Scenarios](#scenarios). |
| [`probectl.py`](probectl.py) | Guest-side client, `python3` from the Command Line Tools. Prints the JSON reply; exit 1 when `ok` is false. |

### Scenarios

`./scenario.sh [--trace] [--ws-dtrace | --ws-dtrace-script NAME.d] [--client-dtrace APPNAME [--client-dtrace-script NAME.d]] [--trace-launched] [--trace-dock] [--reset each|once|none] [--reset-keep NAME]... [--out DIR] SCENARIO...` (from the Mac use [`remote-scenario.sh`](remote-scenario.sh)) (guest, from `~/sugarplum-probe`; `SUGARPLUM_HARNESS_SUDO_PASSWORD` is required, with or without `--trace`: `launch.sh` uses sudo, and scenario.sh stops at once when it is unset). It starts the probe if `ping` fails. Per scenario it saves `windows --all` before, runs an event tap (`<s>-tap.jsonl`), the actions, `tap-stop`, `windows` after (`<s>-windows-before.json`, `<s>-windows-after.json`) and a `capture` of the largest layer-0 window of the target app (`<s>-final.png`). One line per step; the first failed `probectl` call stops the run. Output defaults to `~/sugarplum-probe/scenarios/<time>/`; with `--trace` the apps it launched (through `launch.sh --trace --relaunch`) leave their `<procname>-<pid>.jsonl` in `<out>/trace/`, copied from the trace dir `launch.sh` reported (Calculator's is in its container). A run turns Do Not Disturb on (`defaults -currentHost` in the GUI session, then NotificationCenter is restarted, which also dismisses showing banners) and restores the previous state on exit, because a banner in the top-right corner once covered Calculator and swallowed the events meant for it. `--ws-dtrace` runs [`ws-activation.d`](ws-activation.d) on WindowServer for the whole run (`<out>/ws-dtrace.txt`, `ws-dtrace.err`; it waits for the `begin` line, warns when dtrace exits early and stops it on exit). `--client-dtrace APPNAME` attaches [`client-transactions.d`](client-transactions.d) to the newest process of that name after the scenario's prep (`client-dtrace-APPNAME.txt`); `--client-dtrace-script NAME.d` picks another script from this directory (for example [`key-translate.d`](key-translate.d)) and is a usage error without `--client-dtrace`. `--trace-launched` calls `launch.sh --launchd-env on --trace-dir <out>/trace-launched` (with `--backtrace $SUGARPLUM_HARNESS_TRACE_BACKTRACE`, default 0) first and `off` on exit, so apps that launchd starts during the run (Dock clicks, `open`) are traced; sandboxed apps fall back to their container (see [Tracer](#tracer)), and at the end the new `~/Library/Containers/*/Data/sugarplum-trace/*.jsonl` files are copied to `<out>/trace-launched/` (the probe itself is traced too if the run restarts it). Nothing is hard-coded to screen positions: windows are found with `windows` (owner name, layer 0, largest) and every click is window-relative.

| Scenario | What it does |
| --- | --- |
| `paired` | The Debian `paired` steps: TextEdit (Cmd+N if only the open panel shows), then Calculator; Calculator `1 + 1 =`; right shift held across a click into TextEdit and `aqua`; delete x4; Caps Lock steps; `aqua text`; drag TextEdit's bottom-right corner by (+82,+68); Cmd+Z; click the close button (a save sheet is answered with Cmd+Delete, the "Delete" button, and the run fails unless the document window is gone within about 3 s); Calculator `2 + 3 =`. Each click that switches apps (`switch_click`) checks that the app became active (`probectl.py apps`, the `active` flag of its pid, for about 1 s) and otherwise falls back to `activate-app --pid`, failing if `frontmost_pid` is still not the app; each is logged in `paired-activation.log` as `time app pid x y click|fallback`. Calculator is parked by its title bar at about (840,60) (clear of TextEdit after its resize and above the Dock); the run fails if it did not move.  PNGs: `paired-{held-shift,caps-lock,typed,resized,calculator-return}.png`. Use with `--trace`. |
| `click`, `double-click`, `drag` | One click, a double and a triple click, a text-selecting drag, in a TextEdit document (text typed before the tap starts). |
| `keys-modifiers` | Key `a` with shift, control, option, command, each held with its left and right key code. |
| `dead-key` | Option-E, then E. |
| `layout-key` (K-1) | TextEdit with the German input source selected (`probectl.py input-source --id com.apple.keylayout.German`, which returns the previous source; it is restored at the end and by scenario.sh's exit cleanup): key `y` (16), then `z` (6), which German swaps. Meant for `--client-dtrace TextEdit --client-dtrace-script key-translate.d`, together with `dead-key`. |
| `scroll` | Line then pixel scroll up and down over a 40-line document (`post scroll` sets no phase or momentum). |
| `menu-open` | Ctrl+F2, four Right, Down opens TextEdit's Format menu (`menu-open-windows-open.json` has the windows while open), then Escape twice. `SCENARIO_FORMAT_X=<x>` clicks the menu bar at that x instead. |
| `sheet`, `modal` | The probe's own `test sheet` and `test modal` (captures `sheet-open.png`, `modal-open.png`; the modal is ended with Return). |
| `activation-launch` (A-3) | TextEdit launched with `open -a`, Calculator from its Dock tile (found with `dock-items`), the tile again while Calculator runs, the probe activating itself, the probe activating Calculator, then Cmd-Tab. Steps `open-launch`, `dock-launch`, `dock-reactivate`, `self-activate`, `activate-other`, `cmd-tab`. |
| `activation-clicks` (A-4, A-5) | Probe windows (Normal, Floating and Nonactivating panels, a tooltip window, a status item) to the right of TextEdit (moved left if needed; the run fails on overlap). For each target TextEdit is activated and must be frontmost, then: left click on Normal, Cmd-click, right click, middle click, left click on the Floating panel, on the Nonactivating panel's text field, on the status item, hover for the tooltip (a new probe window is clicked, `tooltip-window=none` otherwise), a popup menu opened while the probe is inactive (its middle item is clicked), the modal alert and a sheet clicked while TextEdit is active (Return ends them). `activation-clicks-windows-setup.json`, `...-tooltip-windows.json`, `...-popup-menu-windows.json`. |
| `close-key` | The probe with a floating panel and windows A and B (B key): `test close_key`; then TextEdit with two documents: Cmd+W (a save sheet is answered with Cmd+Delete). |
| `ordering-textedit` (O-1, O-3, O-4) | TextEdit through `open -a` (untitled document), then, each followed by 1.5 s and a snap: `new-window` (Cmd+N), `click-other-window` (title bar of the older window), `close-window` (Cmd+W), `minimize` (Cmd+M), `restore` (the minimized window's Dock item, else an AppleScript fallback, noted in the steps log), `type-and-close` (save sheet open, then Cmd+Delete), `open-panel` (Cmd+O, Escape), `font-panel` (Cmd+T twice), `switch-app` (Calculator, then TextEdit through `activate-app`). Use `--ws-dtrace-script ws-ordering.d --client-dtrace TextEdit --trace-launched`. |
| `ordering-finder` (O-1, O-2) | Finder restarted (`launch.sh --launchd com.apple.Finder` under `--trace-launched`, honouring `SUGARPLUM_HARNESS_TRACE_BACKTRACE` and `_FILTER`; else `launchctl kickstart -k`), snap (a window at launch?), Cmd+N, Cmd+W. |
| `ordering-raw` (O-2, O-4, O-5) | Raw SkyLight windows of the probe (below). Flushed but never ordered window, then SLSOrderWindow front; windows A, B, C (60 pt offsets) with every order mode for A relative to 0 (1, -1, 0, 2, 3, -2) and to B (1, -1, 2), each from the baseline A<B<C; `SLSOrderWindowList` swap and op 2; transactions (async order, sync out+front, level then order, 400 ms gaps); `SLSOrderFrontConditionally` with t zero, now, last_event, stale, future with the probe active, zero and now with TextEdit active, and last_event after a desktop click. |

Every step of the ordering scenarios saves `<scenario>-<nn>-<step>-windows.json` (`windows --all --detail`) and, for the raw commands, `<scenario>-<nn>-<step>-reply.json` (return codes, window stacks before and after, transaction object facts).

### Raw ordering commands

The probe's `raw_window`, `raw_close`, `sls_order`, `sls_order_list`, `sls_order_front_conditionally` and `sls_transaction` ([`CommandsOrdering.m`](app/CommandsOrdering.m); `probectl.py raw-window`, `raw-close`, `sls-order`, `sls-order-list`, `sls-order-front-conditionally`, `sls-transaction`) call SkyLight directly on windows made with `SLSNewWindow`, so AppKit does not interfere. Prototypes and where each comes from are in [`SPSkyLight.h`](app/SPSkyLight.h). Every reply has `stack`: the probe's windows in stacking order (on-screen ones front to back with `z`, then off-screen ones with `z` null) with `number`, `z`, `layer`, `level`, `onscreen`, `ordered_in`, `raw`, `bounds`. `raw_window` fills the window through `SLWindowContextCreate`, optionally calls `SLSFlushWindow`, and orders it (`front` and `above` are mode 1, `below` is -1, relative window `--rel`, default 0). `sls_order_front_conditionally` takes `t` as nanoseconds, `zero`, `now` (`mach_absolute_time` in ns), `last_event` (timestamp of the last event AppKit delivered to the probe, any type), `stale` (that minus 1 s) or `future` (now + 10 s). `sls_transaction` sleeps `gap_ms` between operations and reports the stacks after each, the commit's return value, and the transaction object's CF type id and description, retain count and `SLSTransactionGetTypeID`.

Each step of the three activation scenarios writes `<scenario>-steps.log` (`<wall ms> <step> <details>`, then `front=<pid> owner=<pid>` and `<name> pid= active= key= main=` per regular app from `apps --detail`) and appends the probe's `state` (cleared after each read) to `<scenario>-probe-state.jsonl`. The wall ms are comparable with the DTrace lines.

### Reset

`./reset.sh [--no-baseline] [--keep APP_NAME]... [--keep-traces] [--out DIR]` (guest, `SUGARPLUM_HARNESS_SUDO_PASSWORD` required) puts the VM in one reproducible state and verifies it; idempotent, one line per step. `scenario.sh` runs it before every scenario by default (`--reset each`; `once` = before the first only, `none` = never; `--reset-keep NAME` is passed on as `--keep`), output in `<out>/reset-<scenario>/` (`reset-state.txt`, `reset-windows.json`, `reset-apps.json`), wall times in `<out>/resets.log`. `--trace-launched` and `--ws-dtrace` start after the first reset, and the launchd tracer is switched off around each later reset, so the probe and Dock that the reset relaunches are not traced; `--trace-dock` restarts the Dock under the tracer after each reset (`<out>/trace-dock/`). Reset steps: (a) baseline settings, (b) wake the display, kill ScreenSaverEngine, kill the dialog agents (UserNotificationCenter, CoreServicesUIAgent, Problem Reporter, SoftwareUpdateNotificationManager, Keychain Circle Notification) and restart NotificationCenter, (c) SIGKILL every regular app except Finder, the probe and `--keep` names, delete saved application state and autosave folders, (d) delete Calculator's and TextEdit's preferences (container and `~/Library/Preferences`; Calculator returns to Basic mode and default frames), (e) relaunch the probe (first, so a newly deployed build answers the later commands), (f) close Finder windows (`close_windows`), (g) restart the Dock, (h) `input_reset` and park the pointer at the screen centre, (i) empty the pasteboard and delete stale traces (kept with `--keep-traces`, which scenario.sh passes after the first reset because it copies traces out at the end), (j) activate Finder. The verification first waits (up to 5 s) until two on-screen window lists 0.5 s apart agree, because a restarted Dock reorders its windows for a moment, and then fails (exit 1) unless only Finder and the probe (plus `--keep`) are regular apps, Finder is frontmost, every on-screen window belongs to Window Server, Dock, Finder (desktop window only), SystemUIServer, Control Center, Spotlight, TextInputMenuAgent or the probe (status items only), there is one Space per display and no modifier or Caps Lock is left. A locked screen exits 3 (`reset.sh: screen is locked; ...`); scenario.sh passes the status through and `remote-scenario.sh` unlocks and retries.

**Persistent guest changes** (step a, each written only when it differs, skipped with `--no-baseline`): screen saver `idleTime` 0 (`-currentHost`), `sysadminctl -screenLock off`, `pmset -a displaysleep 0 sleep 0`, `com.apple.CrashReporter DialogType none`, global `NSQuitAlwaysKeepsWindows` false, Dock `show-recents` false, TextEdit `NSShowAppCentricOpenPanelInsteadOfUntitledFile` false (written to both the plain and the container domain), global `AppleInterfaceStyle` deleted, `softwareupdate --schedule off`. Everything else the reset does (killing apps, deleting preferences of Calculator and TextEdit and saved state) repeats on every run.

### Tracing a launchd agent (Dock, Finder)

Agents that launchd starts cannot be exec'd by hand. `./launch.sh --launchd com.apple.Dock.agent [--settle 15] [--backtrace N] [--filter ..] [--skip ..] [--max-calls N] [--trace-dir D]` (as root, `SUGARPLUM_HARNESS_SUDO_PASSWORD`) sets `DYLD_INSERT_LIBRARIES` and the tracer variables in the user's launchd domain with `launchctl asuser <uid> launchctl setenv`, runs `launchctl kickstart -k gui/<uid>/LABEL`, waits `--settle` seconds, unsets every variable it set (also on error) and prints the job's new pid. The trace directory defaults to `/tmp/sugarplum-trace` (created mode 0777). **Every other agent that launchd starts during that window is traced too**, so expect extra `<procname>-<pid>.jsonl` files. Verified by hand for `com.apple.Dock.agent` and `com.apple.Finder`.

`./launch.sh --launchd-env on|off [--backtrace N] [--filter ..] [--skip ..] [--max-calls N] [--trace-dir D]` is the same environment without the kickstart: `on` sets it in the launchd domain and leaves it set (every app launched from then on is traced, for example by a Dock click or `open -a`; it prints each variable it set), `off` unsets all of them. Run `off` when done.

### Launching facts (verified on 11.7.11)

- A process started from an SSH session has no WindowServer connection. `launchctl asuser <uid> sudo -u <user> ...` (run as root) starts it in the GUI session; `open --env` does not exist on 11.7.
- TCC attributes an exec'd process to its **responsible process**, which is `sshd-keygen-wrapper` for anything started from SSH, so the probe's grants are ignored. `launch.sh` therefore starts a plain `.app` through `open -n` (the app is then its own responsible process). `--trace`, `--env` and `--direct` exec the binary instead, which is the only way to pass `DYLD_INSERT_LIBRARIES`; such a process (traced Calculator) needs no TCC grants, but a traced *probe* cannot post events.
- Apple's apps accept `DYLD_INSERT_LIBRARIES` with SIP and AMFI off (Calculator and the probe were both verified). Calculator is **sandboxed** and may write only inside its container, so `launch.sh --trace` sets `SUGARPLUM_HARNESS_TRACE_DIR` to `~/Library/Containers/<bundle id>/Data/sugarplum-trace` (created for it) and prints that path.
- The traced launch passes through `env` and `sh`, which are traced too and leave tiny `sh-<pid>.jsonl` and `bash-<pid>.jsonl` files holding only the `_trace_loaded` line.

## Tracer

Environment (read once at load): `SUGARPLUM_HARNESS_TRACE_DIR` (default `/tmp/sugarplum-trace`), `SUGARPLUM_HARNESS_TRACE_BACKTRACE` (frames, default 0), `SUGARPLUM_HARNESS_TRACE_FILTER` (comma list of function names to log), `SUGARPLUM_HARNESS_TRACE_SKIP` (comma list never logged, also for hand-written wrappers) and `SUGARPLUM_HARNESS_TRACE_MAX_CALLS` (per-function cap on logged calls of generic wrappers, default 10000, 0 = unlimited). See [`ENVIRONMENT_VARIABLES.md`](../../docs/ENVIRONMENT_VARIABLES.md). The `_trace_loaded` line records `backtrace`, `filter`, `skip` and `max_calls`, and `dir` (the directory the file was really opened in). A sandboxed app (Calculator, TextEdit) started by launchd cannot write to `SUGARPLUM_HARNESS_TRACE_DIR`, so when the first `open()` fails the tracer tries `$HOME/sugarplum-trace/` (when `$HOME` is inside `/Library/Containers/`) and then `$HOME/Library/Containers/<bundle id>/Data/sugarplum-trace/`, creating each directory mode 0777.

Each line: `ns` (monotonic), `ms` (wall), `pid`, `tid`, `fn`, `args`, `ret`, optional `bt` (array of `Image`symbol+offset` strings). `_trace_loaded` is the first line. Generated records add `dur` (ns from entry to exit), `out` (values of out pointers, read after the call) and, for unverified functions, `"raw":true`. `_trace_capped` (`args.fn`, `args.max`) is written once when a function reaches its cap, and `_trace_counts` (`args.counts`: calls per generic function, capped or filtered ones included) at process exit and, because Apple apps usually end by sudden termination or `_exit` and skip `atexit`, also from the call path whenever a generic function is called and at least 2 s have passed since the last such record (one compare-exchange picks the writing thread; no timer thread). Every record is cumulative: read the last one.

### What is wrapped

Every function in [`trace/skylight-functions-20G1443.txt`](trace/skylight-functions-20G1443.txt) (1485 names, the `__text` exports of Big Sur's SkyLight) is interposed exactly once, in one of three ways:

- **Hand-written** (16, [`trace/trace_skylight.c`](trace/trace_skylight.c)): a typed C wrapper per function with a verified prototype (table below), plus decoding that needs code: `SLSSetMenuBars` logs `bars` and `attrs` as structural JSON plus `bars_desc`/`attrs_desc` (`CFCopyDescription`), `menuBarMenuTitlesArray` entries come out as `{"rect": {x,y,w,h}}` and `menuBarTitleMaterialTintColor` as `{"cgcolor": {space, components, alpha}}`. `SLSNewWindowWithOpaqueShapeAndContext` adds `wid`; `SLEventCreateNextEvent` puts the decoded event in `args.event` (type, location, window-relative `window_loc`, flags, timestamp, non-zero integer fields 0-12, 36-60, 91, 92) and is **not** logged when it returns NULL (AppKit polls constantly). `SLSOrderWindowList` logs the arrays before the call.
- **Generated, typed**: the signature is known, so the record has named arguments, the typed return and the `out` values. Signatures come from our own SkyLight C ABI (`abi! { fn ... }` blocks in [`crates/skylight-ffi/src/`](../../crates/skylight-ffi/src/lib.rs), checked against the Big Sur binary) and from [`trace/signatures.txt`](trace/signatures.txt).
- **Generated, unverified**: no signature. The record has `"args":{"a0":"0x..",...,"a5":"0x.."}` (the six integer argument registers), `"ret":"0x<rax>"` and `"raw":true`. Nothing is read through those values.

The generated wrappers use one trampoline ([`trace/trace_generic.S`](trace/trace_generic.S), x86_64 SysV, with [`trace_generic.c`](trace/trace_generic.c) and the shared offsets in [`trace_generic.h`](trace/trace_generic.h)) that never depends on the prototype. It saves the argument registers (`rdi rsi rdx rcx r8 r9`, `rax`, `r10`, `xmm0`-`xmm7`) and asks the C side whether to log. If not (tracer off, re-entrant, filtered, skipped, capped) it restores them and jumps to the original, so the call is untouched. If so, it copies 48 stack words of the caller, calls the original with the same registers, saves `rax rdx xmm0 xmm1`, writes the record and returns the original's values. It has CFI, so exceptions and frame-pointer backtraces pass through it, and the thread-local guard is not held while the original runs, so nested traced calls log. Every name is referenced weakly: one missing at run time binds to 0 instead of aborting the load (the tracer links with `-Wl,-undefined,dynamic_lookup` because a few Big Sur names are not in the SDK's `SkyLight.tbd`).

**Rule**: hand-written wrappers and signatures are only for verified prototypes. Everything else is traced raw, which is safe because the trampoline does not use the prototype.

**To add a signature** (after disassembling the function, see below): add a `NAME sig` line to [`trace/signatures.txt`](trace/signatures.txt) (or write the function in the `abi!` block with the checked ABI). **To hand-write a wrapper**: add the wrapper and an `SP_INTERPOSE` line to `trace_skylight.c`; the generator then leaves that name out. **To regenerate the names list**: the command is in the header of `skylight-functions-20G1443.txt` (it needs `media/20G1443/dyld/dyld_shared_cache_x86_64`). `build.sh` reruns `gen-trace-table.py`, which fails on a name in `signatures.txt` that is not in the list or has a hand-written wrapper, a malformed signature or a duplicate, and prints one summary line (total, typed, unverified, hand-written excluded). A function whose Rust parameter or return type is not in its type map stays unverified, with a warning.

Two caveats: the arguments are read from the registers, so a typed signature that is wrong gives wrong values (never a crash, except `cf` and the pointers read by `psn`, `ipt` and the out kinds, which are dereferenced); and `calls` in `_trace_counts` counts every call that reaches the tracer while it is enabled, logged or not.

### Signature kinds

`RET:name=kind,name=kind,...` (no arguments: `RET:`). Arguments take the next integer register (`rdi rsi rdx rcx r8 r9`, then the next caller stack word) or SSE register (`xmm0`-`xmm7`, then stack) as the kind says.

| Kind | Meaning |
| --- | --- |
| `i` `u` `l` | int32, uint32, int64 as a JSON number |
| `x` `q` | uint32, uint64 as a `"0x.."` string |
| `b` `h` | uint8, uint16 as a number |
| `p` | pointer as a hex string, never dereferenced |
| `cf` | CoreFoundation object, logged like the hand-written wrappers (structure plus `<name>_desc`) |
| `psn` `ipt` | pointer to a `ProcessSerialNumber` / `CGPoint`, read at entry when non-NULL (`{"hi","lo"}`, `{"x","y"}`) |
| `o1` `o2` `o4` `o8` `o4u` | out pointer to a signed integer of that many bytes / uint32, read after the call into `out` |
| `of4` `of8` `op` `orect` `opt` `opsn` | out pointer to float, double, pointer-sized value (hex string), `CGRect`, `CGPoint`, `ProcessSerialNumber` |
| `f` `d` | float, double (SSE) |
| `pt` `sz` | `CGPoint`, `CGSize` by value: two SSE registers, or two stack words when fewer than two are left |
| `rect` | `CGRect` by value: four stack words |

Return kinds: `v` (null), `i u x l q b p cf f d pt sz`, and `rect` (returned through a hidden pointer that takes the first integer register; read after the call). An out pointer that is really an array or buffer must be `p`: the ABI derivation maps `*mut T` to an out kind, so such functions have an override in `signatures.txt`.

### Under Darling

The same dylib runs inside Apple apps under Darling (x86_64 Mach-O, built by `build.sh`). On the Mac: `harness/macos-probe/build.sh`, then `just vm-stage` (it copies `dist/macos-probe/libsugarplum-trace.dylib` to `~/sugarplum-work/stage/` when it exists). Run `just vm-test` with `SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1`, optionally with `SUGARPLUM_HARNESS_TRACE_BACKTRACE`, `_FILTER`, `_SKIP` and `_MAX_CALLS`. `trace_setup` (`sugarplum-vm-trace.sh`) installs the dylib to `$DPREFIX/usr/lib/`, appends it to the app's `DYLD_INSERT_LIBRARIES` and points `SUGARPLUM_HARNESS_TRACE_DIR` at a `trace/` directory in the app's log directory, so the trace of the attempt that passed stays with the run's logs. Host paths on the VM, each `trace/<procname>-<pid>.jsonl` (children that inherit the insert are traced too): Calculator and TextEdit (`paired`, `calculator`) `~/sugarplum-work/logs/<runner>-<time>/<name>-<attempt>/trace/`, and in `menus`/`menu-perf` `~/sugarplum-work/logs/finder-<time>/<name>/trace/`; Finder (`finder`, `finder-folder`, `finder-browse`, `menus`, `menu-perf`) `~/sugarplum-work/logs/finder-<time>/trace/`; Dock (`dock`) `~/sugarplum-work/logs/dock-<time>/trace/`; `dock-launch` Dock `~/sugarplum-work/logs/dock-<time>/trace/` and its Finder `.../finder/trace/`. The SDDM `desktop-session` clients do not inherit the variable. Without the variable the launch command is unchanged. Compare with a Big Sur trace of the same app:

```sh
harness/macos-probe/trace-diff.py logs/vm/bigsur-trace-dir logs/vm/<run>/calculator-1/trace --proc Calculator
```

If `proc_pidpath` fails under Darling the file is named after `getprogname()` instead of `unknown`.

### Offline test

`harness/macos-probe/test.sh` builds a fake library, the shipped tracer sources against a test table and an executable on this Mac (x86_64 under Rosetta), runs the executable plain and with the tracer inserted, and checks the JSONL, including a run that ends with `_exit` and must still have a periodic `_trace_counts`: typed arguments, returns and `out` values for six ints, ten integer arguments, mixed int/float/double, a 16-word struct by value, `CGPoint` + `CGRect`, a `CGRect` result, out pointers, a variadic function and CoreFoundation values, nesting through a callback, a function missing from the library, raw records, the cap, `_trace_counts`, the filter and skip lists, backtrace frames, callee-saved registers and threads. It also runs `gen-trace-table.py` on the real inputs and `trace-diff.py --self-test`, and removes its scratch directory under `dist/`.

### Comparing two traces

```sh
harness/macos-probe/trace-diff.py bigsur-dir darling-dir --proc Calculator --label-a bigsur --label-b darling
harness/macos-probe/trace-diff.py a.jsonl b.jsonl --json --only SLSOrderWindow,SLSSetWindowLevel
```

Each side is a `.jsonl` file or a directory (`--proc NAME` selects `NAME-<pid>.jsonl`, otherwise the largest file is taken and named). It reports functions only one side calls, differing call counts (`--count-ratio`, default 2; totals come from the last `_trace_counts`), differing return values, arguments and `out` values (`--max-values`), the first unmatched calls of each function's aligned call sequences (`--max-mismatches`, with their `ns` offset from the trace start) and the order of first calls. Addresses become `ptr` and connection, window, space, context, process and transaction numbers become ordinals of first appearance (`--volatile NAME` adds more), so two systems that number differently still align. Raw records compare their return only (low 32 bits), flagged `(raw)`. `--only`, `--ignore`, `--raw-args`, `--json`; exit status 0 with or without differences, 2 for unreadable input. `--self-test` runs built-in fixtures.

Interposition **does** catch calls made from HIToolbox and AppKit inside the dyld shared cache (verified: `SLSSetMenuBars` from `HIToolbox MenuBarInstance::SetServerBounds`, `SLEventCreateNextEvent` from `HIToolbox PullEventsFromWindowServerOnConnection`). A `dlopen`ed copy does not interpose (dyld applies `__interpose` only for inserted libraries); the probe's `trace` command just loads it and says so.

### Verified prototypes

Checked against Big Sur 11.7.11 `SkyLight` with `lldb -p <pid> --batch -s cmds` and `disassemble -n NAME` on the guest (attach as root, then detach).

| Function | Prototype |
| --- | --- |
| `SLSSetMenuBars` | `int (int cid, CFArrayRef bars, CFDictionaryRef attrs)`; NULL `bars` gives `0x3e9` |
| `SLSSetBackgroundEventMask` | `int (int cid, uint32_t mask)` |
| `SLSSetBackgroundEventMaskAndShape` | `? (int cid, uint32_t mask, region)`; the return is whatever the serializer leaves in `eax` (effectively void), logged as `int` |
| `SLSInputButtonState` | `uint8_t (uint32_t kind, uint32_t button)`, `setne al`: 8 bits, `kind` must be 1; the wrapper zero-extends |
| `SLSInputModifierKeyState` | `uint8_t (uint32_t kind, int key)`, `setne al`; `kind` 0 or `0x80000000`, `key` <= 8 |
| `SLSCopyActiveMenuBarDisplayIdentifier` | `CFStringRef (int cid)`, +1 |
| `SLSOrderWindow` | `int (int cid, int wid, int mode, int rel_wid)` (`cid` unused in the body) |
| `SLSOrderFrontConditionally` | `int (int cid, int wid, uint64_t arg)`; `arg` is one 8-byte integer-class value copied into the message, meaning unknown |
| `SLSTransactionOrderWindow` | `void (txn *, int wid, int mode, int rel_wid)`; `mode` is encoded as one byte |
| `SLSSetWindowAlpha` | `int (int cid, int wid, float alpha)`, alpha in `xmm0` as a 32-bit float |
| `SLSSetWindowLevel` | `int (int cid, int wid, int level)` |
| `SLSNewWindowWithOpaqueShapeAndContext` | `int (int cid, int type, CFTypeRef region, CFTypeRef opaque, int options, uint64_t *tags, float x, float y, int tag_bits /*32 or 64, stack*/, int *out_wid /*stack*/, void *context /*stack*/)` |
| `SLSReleaseWindow` | `int (int cid, int wid)` |
| `SLEventCreateNextEvent` | `CGEventRef (void)` |
| `SLEventGetWindowLocation` (used, not wrapped) | `CGPoint (CGEventRef)` |
| `SLSSetWindowProperty` | `int (int cid, int wid, CFStringRef key, CFTypeRef value)`; `value` may be NULL; `0x3e8` for a bad connection or window |
| `SLSOrderWindowList` | `int (int cid, uint32_t *wids, int *ops, uint32_t *rels, int count)`; `count` up to `0x400`, 1 tail-calls `_CGSOrderWindow`; rewrites op 2 to 1 in the caller's arrays, so the wrapper logs the list before the call |
| `SLSHWCaptureWindowList` (probe) | `CFArrayRef (int cid, const uint32_t *wids, uint32_t count, uint32_t options)`, array of `CGImage`; `cid` 0 means the main connection |
| `SLSCopyManagedDisplaySpaces` (probe) | `CFArrayRef (int cid)`, +1 |
| `SLSMainConnectionID` (probe) | `int (void)` |
| `SLSGetMenuBarDrawingStyle`, `SLSGetActiveMenuBarDrawingStyle` (probe) | `int (int cid, int32_t *out)` |
| `SLSGetMenuBarAutohideEnabled` (probe) | `int (int cid, uint8_t *out)` |
| `SLSMenuBarExists` (probe) | `uint8_t (int cid)` |
| `SLSGetProcessMenuBarWindowList` (probe) | `int (int cid, int /*unused in this build*/, uint32_t capacity, uint32_t *list, uint32_t *count)` |

Left **unverified (traced raw)**: `SLSGetMenuBar` (five arguments: rect, double and byte outputs plus a fifth pointer whose type was not identified) and `SLSGetRevealedMenuBarBounds` (returns a `CGRect` through a hidden pointer; the second argument is an 8-byte value of unknown meaning).
`SLSNewWindowWithOpaqueShapeAndContext`, `SLSOrderWindow` and `SLSSetBackgroundEventMaskAndShape` are verified from the disassembly but were not hit by any scenario in the 2026-12-20 runs, so their wrappers are untested at run time.

## Probe protocol

One JSON object per line over `/tmp/sugarplum-probe.sock` (`SUGARPLUM_HARNESS_PROBE_SOCKET`, mode 0600, owned by the user). Request: `{"cmd": ..., "id": optional, "timeout": seconds (default 30), ...}`. Reply: `{"ok": true, ...}` or `{"ok": false, "error": "..."}`, with `id` echoed. Requests on one connection run in order. Coordinates are global points, origin top-left.

| `cmd` | Request fields | Result |
| --- | --- | --- |
| `ping` | | `pid`, `uid`, `version`, `commands`, `permissions` (accessibility, screen_capture, listen_event, post_event), `tracer_inserted` |
| `windows` | `all` (bool, include off-screen), `detail` (bool) | `count`, `order_note`, `windows[]` in stacking order (`kCGWindowListOptionAll` is **not** ordered, so the on-screen windows come first in the order of `kCGWindowListOptionOnScreenOnly`, front to back, then with `all` the off-screen ones): `z` (0 = frontmost on-screen window, null when off screen and unordered), `index` (position in the reply), `number`, `owner_pid`, `owner_name`, `layer`, `bounds`, `alpha`, `onscreen`, `store_type`, `sharing_state`, `name`, `memory`; with `detail` also, from SkyLight on the probe's main connection, `level` (`SLSGetWindowLevel`), `tags` (`"0x.."`, the first 64 bits from `SLSGetWindowTags`) and `ordered_in` (`SLSWindowIsOrderedIn`), each null plus `<field>_error` (the CGError) when the call fails for a window. `probectl.py windows --all --detail`; compare with our server's list using [`window-diff.py`](window-diff.py) |
| `capture` | `wid`, `path`, optional `options` (default `0x200\|0x800`), `no_fallback` | PNG written; `method` (`SLSHWCaptureWindowList`, else the `CGWindowListCreateImage` fallback), `width`, `height`, `bytes`, `nontransparent_pixels`, `nonblack_pixels` |
| `post` | `action`: `move`, `down`, `up` (`x`,`y`,`button`), `click` (`x`,`y`,`count`,`hold`,`button` = `left`, `right` or `other`), `drag` (`x1`,`y1`,`x2`,`y2`,`steps`,`duration`), `key` (`keycode`, `down_only`/`up_only`), `scroll` (`dy`,`dx`,`units`,`x`,`y`); all take `flags` (`"cmd,shift"` or a number), which are always set on every key, mouse and scroll event (omitted means none, so no stale modifier state is inherited; a modifier key event such as `key 56 --down-only --flags shift` still carries its flag) | `posted` (via `CGEventPost(kCGHIDEventTap)`) |
| `tap_start` / `tap_stop` | `path`, optional `where` (`session`, `hid`) | A listen-only tap writes one JSON line per event (all types): `type`, `loc`, `flags`, `timestamp`, `target_pid`, `source_pid`, `window_51`, `window_under_pointer`, `fields`. `tap_stop` returns `events` |
| `menubar` | | `cid`, `exists`, `drawing_style`, `active_drawing_style`, `autohide`, `active_display`, `process_menubar_windows`, `displays` |
| `spaces` | | `displays`: the `SLSCopyManagedDisplaySpaces` dump |
| `test` | `scenario`: `activate`, `window`, `panel` (`floating` default on, `nonactivating`, `becomes_key_only_if_needed`, `hides_on_deactivate`: always set explicitly), `tooltip` (a window with a 200x60 button, tooltip `Sugarplum tooltip`), `status_item` (`menu`: items One and Two, else the button action counts in `status_item_actions`; `activate` default off), `close_key` (plain `close` of the key window), `menubar_titles` (`titles`), `sheet`, `modal` (`modal_seconds`), `popup_menu` (`x`,`y`,`menu_seconds`, `activate` default off), `close` (also panels, the tooltip window and the status item); optional `x`,`y`,`w`,`h`,`title`,`settle`; `activate` defaults to on for `window`, `panel`, `tooltip` and `menubar_titles` | Scenario ids (`window_number`, `panel_window_number` and `level`, `tooltip_target` `{x,y}` (global top-left), `status_window_number` and `status_frame` `{x,y,w,h}`, `closed_window_number` with `key_window` and `main_window`, `sheet_window_number`, `modal_window_number`, ...), `windows` (this process's CGWindows) and `new_windows` |
| `state` | optional `clear` (reset the two logs) | The probe's own view: `active`, `key_window`, `main_window`, `windows[]` (`number`, `class`, `title`, `level`, `visible`, `is_key`, `is_main`, `can_become_key`, `can_become_main`), `mouse_downs` (last 50 local mouse-downs: `ms` wall clock, `type`, `window`, `app_active` at that moment, `click_count`, `flags`), `status_item_actions` (cumulative), `activation_log` (last 50 `{ms, what[, window]}` for DidBecomeActive/DidResignActive and the window key notifications) |
| `close_windows` | `pid` or `bundle_id` | AX: presses the close button of every `AXWindows` entry (the Finder desktop is not in that list; unverified on 11.7). `closed` (count) and `remaining` (`title`, `window`) after up to 1 s |
| `input_reset` | | Key-ups for every modifier (56/60, 59/62, 58/61, 55/54, 63), left/right/other mouse-ups at the pointer, Caps Lock off (key 57, then `IOHIDSetModifierLockState`), US layout selected. `flags_before`/`flags_after` (`hid`, `session` hex), `caps_actions`, `caps_lock_after`, `modifiers_left`, `input_source_before`/`input_source_after` |
| `dock_items` | | AX on `com.apple.dock`: `items[]` of the AXList with `title`, `subrole`, `frame` `{x,y,w,h}` (global top-left points), `running` (`AXIsApplicationRunning` or null), `url` |
| `activate_app` / `apps` | `pid` or `bundle_id` / `all`, `detail` | Activate another app (`frontmost_pid` confirms) / running GUI apps. `detail` adds per app `psn` (`{hi,lo}` from `GetProcessForPID`, null on failure), `key_window` and `main_window` (CGWindowIDs of the AX focused and main window through the private `_AXUIElementGetWindow`, 0.5 s AX timeout; null plus `key_window_error`/`main_window_error` on failure; the probe's own entry uses AppKit) and, at the top level, `frontmost_pid` and `menubar_owner_pid` |
| `trace` | `path` | `dlopen`s the tracer (does not interpose; see above) |
| `quit` | | exits |

Notes: the probe holds an `NSProcessInfo` activity for its whole life (and sets `NSAppSleepDisabled`), because App Nap otherwise stretches its `usleep` calls to ~10 s while it is not the frontmost app. AppKit modal and menu tracking loops do not service the main queue, so `modal` and `popup_menu` reply from a background queue and end themselves with a common-modes timer. A sheet or modal needs the probe to be the active app (the scenarios activate it).
