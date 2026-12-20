# macos-probe

A debug probe for the **Big Sur 11.7.11 (`20G1443`, Intel) reference VM** (`bigsur`, SIP and AMFI off). It shows how Apple's own apps and WindowServer behave (menu bar, events, windows) with far more control than DTrace or lldb. Two parts:

- `libsugarplum-trace.dylib` (C, CoreFoundation/CoreGraphics only): inserted into any app with `DYLD_INSERT_LIBRARIES`. It interposes SkyLight calls (`__DATA,__interpose`) and writes one JSON object per call to `<dir>/<procname>-<pid>.jsonl`.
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
| [`build.sh`](build.sh) | Builds both parts into `dist/macos-probe/` (override with `SUGARPLUM_BUILD_PROBE_DIR`) and fails unless `LC_DYLD_INFO_ONLY` is present and `LC_DYLD_CHAINED_FIXUPS` absent. |
| [`deploy.sh`](deploy.sh) | `scp`s the build to the Big Sur VM and re-signs it there. Exits 2 for any other VM. |
| [`launch.sh`](launch.sh) | Guest-side. `launch.sh [--trace] [--relaunch] [--direct] [--backtrace N] [--filter a,b] [--trace-dir D] [--env K=V] APP [-- args]`. `APP` is a `.app`, a Mach-O path or a bundle id. |
| [`tcc.sh`](tcc.sh) | Guest-side, sudo. Writes the four TCC grants for the bundle id with an `identifier "..."` code requirement (so rebuilt ad-hoc binaries keep working) and restarts `tccd`. |
| [`probectl.py`](probectl.py) | Guest-side client, `python3` from the Command Line Tools. Prints the JSON reply; exit 1 when `ok` is false. |

### Launching facts (verified on 11.7.11)

- A process started from an SSH session has no WindowServer connection. `launchctl asuser <uid> sudo -u <user> ...` (run as root) starts it in the GUI session; `open --env` does not exist on 11.7.
- TCC attributes an exec'd process to its **responsible process**, which is `sshd-keygen-wrapper` for anything started from SSH, so the probe's grants are ignored. `launch.sh` therefore starts a plain `.app` through `open -n` (the app is then its own responsible process). `--trace`, `--env` and `--direct` exec the binary instead, which is the only way to pass `DYLD_INSERT_LIBRARIES`; such a process (traced Calculator) needs no TCC grants, but a traced *probe* cannot post events.
- Apple's apps accept `DYLD_INSERT_LIBRARIES` with SIP and AMFI off (Calculator and the probe were both verified). Calculator is **sandboxed** and may write only inside its container, so `launch.sh --trace` sets `SUGARPLUM_HARNESS_TRACE_DIR` to `~/Library/Containers/<bundle id>/Data/sugarplum-trace` (created for it) and prints that path.
- The traced launch passes through `env` and `sh`, which are traced too and leave tiny `sh-<pid>.jsonl` and `bash-<pid>.jsonl` files holding only the `_trace_loaded` line.

## Tracer

Environment (read once at load): `SUGARPLUM_HARNESS_TRACE_DIR` (default `/tmp/sugarplum-trace`), `SUGARPLUM_HARNESS_TRACE_BACKTRACE` (frames, default 0), `SUGARPLUM_HARNESS_TRACE_FILTER` (comma list of function names). See [`ENVIRONMENT_VARIABLES.md`](../../docs/ENVIRONMENT_VARIABLES.md).

Each line: `ns` (monotonic), `ms` (wall), `pid`, `tid`, `fn`, `args`, `ret`, optional `bt` (array of `Image`symbol+offset` strings). `_trace_loaded` is the first line. `SLSNewWindowWithOpaqueShapeAndContext` adds `wid`; `SLEventCreateNextEvent` puts the decoded event in `args.event` (type, location, window-relative `window_loc`, flags, timestamp, non-zero integer fields 0-12, 36-60, 91, 92) and is **not** logged when it returns NULL (AppKit polls constantly). `SLSSetMenuBars` logs `bars` and `attrs` as structural JSON plus `bars_desc`/`attrs_desc` (`CFCopyDescription`); `menuBarMenuTitlesArray` entries come out as `{"rect": {x,y,w,h}}` and `menuBarTitleMaterialTintColor` as `{"cgcolor": {space, components, alpha}}`.

Layout: `trace/trace.c` (writer, filter, backtrace, thread-local guard; the guard is held only while our own code runs, never around the original call, so nested wrapped calls still log), `trace/trace_json.c` (JSON buffer and CF encoder), `trace/trace_skylight.c` (one wrapper per function plus `SP_INTERPOSE`). To add a function: disassemble it (below), write the prototype as a comment, add the wrapper and the `SP_INTERPOSE` line.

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

Left **unverified and not wrapped**: `SLSGetMenuBar` (five arguments: rect, double and byte outputs plus a fifth pointer whose type was not identified) and `SLSGetRevealedMenuBarBounds` (returns a `CGRect` through a hidden pointer; the second argument is an 8-byte value of unknown meaning).
`SLSNewWindowWithOpaqueShapeAndContext`, `SLSOrderWindow` and `SLSSetBackgroundEventMaskAndShape` are verified from the disassembly but were not hit by any scenario in the 2026-12-20 runs, so their wrappers are untested at run time.

## Probe protocol

One JSON object per line over `/tmp/sugarplum-probe.sock` (`SUGARPLUM_HARNESS_PROBE_SOCKET`, mode 0600, owned by the user). Request: `{"cmd": ..., "id": optional, "timeout": seconds (default 30), ...}`. Reply: `{"ok": true, ...}` or `{"ok": false, "error": "..."}`, with `id` echoed. Requests on one connection run in order. Coordinates are global points, origin top-left.

| `cmd` | Request fields | Result |
| --- | --- | --- |
| `ping` | | `pid`, `uid`, `version`, `commands`, `permissions` (accessibility, screen_capture, listen_event, post_event), `tracer_inserted` |
| `windows` | `all` (bool, include off-screen) | `count`, `windows[]`: `number`, `owner_pid`, `owner_name`, `layer`, `bounds`, `alpha`, `onscreen`, `store_type`, `sharing_state`, `name`, `memory` |
| `capture` | `wid`, `path`, optional `options` (default `0x200\|0x800`), `no_fallback` | PNG written; `method` (`SLSHWCaptureWindowList`, else the `CGWindowListCreateImage` fallback), `width`, `height`, `bytes`, `nontransparent_pixels`, `nonblack_pixels` |
| `post` | `action`: `move`, `down`, `up` (`x`,`y`,`button`), `click` (`x`,`y`,`count`,`hold`), `drag` (`x1`,`y1`,`x2`,`y2`,`steps`,`duration`), `key` (`keycode`, `down_only`/`up_only`), `scroll` (`dy`,`dx`,`units`,`x`,`y`); all take `flags` (`"cmd,shift"` or a number) | `posted` (via `CGEventPost(kCGHIDEventTap)`) |
| `tap_start` / `tap_stop` | `path`, optional `where` (`session`, `hid`) | A listen-only tap writes one JSON line per event (all types): `type`, `loc`, `flags`, `timestamp`, `target_pid`, `source_pid`, `window_51`, `window_under_pointer`, `fields`. `tap_stop` returns `events` |
| `menubar` | | `cid`, `exists`, `drawing_style`, `active_drawing_style`, `autohide`, `active_display`, `process_menubar_windows`, `displays` |
| `spaces` | | `displays`: the `SLSCopyManagedDisplaySpaces` dump |
| `test` | `scenario`: `activate`, `window`, `menubar_titles` (`titles`), `sheet`, `modal` (`modal_seconds`), `popup_menu` (`x`,`y`,`menu_seconds`), `close`; optional `x`,`y`,`w`,`h`,`title`,`settle` | Scenario ids (`window_number`, `sheet_window_number`, `modal_window_number`, ...), `windows` (this process's CGWindows) and `new_windows` |
| `activate_app` / `apps` | `pid` or `bundle_id` / `all` | Activate another app (`frontmost_pid` confirms) / running GUI apps |
| `trace` | `path` | `dlopen`s the tracer (does not interpose; see above) |
| `quit` | | exits |

Notes: the probe holds an `NSProcessInfo` activity for its whole life (and sets `NSAppSleepDisabled`), because App Nap otherwise stretches its `usleep` calls to ~10 s while it is not the frontmost app. AppKit modal and menu tracking loops do not service the main queue, so `modal` and `popup_menu` reply from a background queue and end themselves with a common-modes timer. A sheet or modal needs the probe to be the active app (the scenarios activate it).
