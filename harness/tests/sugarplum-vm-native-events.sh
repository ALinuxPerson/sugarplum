#!/usr/bin/env bash
# Paired TextEdit and Calculator workflow (typing, resize, close, Calculator return) with the
# native SkyLight event path, the stage/native-events overlays,
# and a keyboard layout announced by the compositor (SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT, default us).
# SUGARPLUM_HARNESS_MODE=calculator-apple-skylight (goal 27 step 3, exploratory, report-only) runs the same Calculator
# start on Apple's own SkyLight: prefix-apple-skylight (apple-skylight layer, no Rust SkyLight overlay), the Mach relay job
# (sugarplum-vm-relay.sh) against the same compositor, SkyLight and WatchdogClient in the image list. It does not need
# Calculator to appear: it writes $logs/apple-skylight-report.txt (connection and bundle id, every routine in first-use
# order with counts and outcome, how the process ended with the crash-trace backtrace, the last 30 relay lines) and exits 0
# unless the harness failed or the stock dyld changed. Its verdict lines, from sugarplum-vm-apple-skylight.py:
# `APPLE_SKYLIGHT_WINDOW visible=... drawn=yes|no frames=N wid=... size=... ordered_in=... onscreen=...` (`drawn=yes` needs a
# frame the server accepted for that window in this run and the compositor's texture upload of it) and, as the very last
# line of the run, `APPLE_SKYLIGHT_RESULT ok|degraded reasons=...` (`ok` only if Calculator's 232x321 window came up in time
# (else `startup`), the connection was made, the window is visible and drawn, every menu step below gave the state it should
# (else `menu:<label>`), and every routine the server logged as unhandled is in apple_skylight_expected_unhandled below).
# Before Darling starts, the mode removes Calculator's saved window state from the prefix: a run ends by killing Calculator,
# and AppKit would open the next one in the mode and size the last run left it in.
# After the window is up the mode clicks Calculator's 2, +, 3 and = and takes apple-skylight-result.png (5), then types
# Escape, 4, Shift+= (plus), 5 and = and takes apple-skylight-typed.png (9). Then it clicks View in the menu bar and the
# menu's Scientific item (labels menu-open and menu-chosen), then View again and Basic (menu-reopened and menu-basic), which
# opens the menu a second time in the window it already has and brings Calculator back to 232x321. After each click it takes
# apple-skylight-<label>.png with the window list and prints
# `APPLE_SKYLIGHT_MENU label=<label> onscreen=yes|no|unknown wid=... size=...`: whether a window of Calculator's at level 101,
# a menu, is on screen, which must be yes, no, yes, no. SUGARPLUM_HARNESS_CALCULATOR_CLICKS=0 skips all of it, and the menus
# are then not required. A click or key that fails does not change the exit status. Three informational lines are printed, in
# this order, before the result line:
# `APPLE_SKYLIGHT_EVENTS wakes=N fetches=N records=N` says how many wakeups, event fetches and records the server had for
# Calculator, and `APPLE_SKYLIGHT_BACKING windows=N frames=N opaque=yes|no` how many frames the server published from
# Calculator's Mach window backings and whether any had a visible pixel.
# `APPLE_SKYLIGHT_LATENCY pid=P presses=N answered=N median_ms=N max_ms=N slow=N no_frame=N` (this mode only, from
# sugarplum-vm-input-latency.py) says how long Calculator took to draw after each key and left button press. Nothing reads the
# screenshots or these three lines: the verdict is the window line, the menu lines and the result line above.
# SUGARPLUM_HARNESS_COMPOSITOR_EXIT=1 (opt-in) then stops the compositor once the window is drawn, waits 3 s and prints
# `APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=yes|no` from whether the app is still running: what a write to the gone
# compositor's socket does under Darling (SO_NOSIGPIPE), seen from outside. (`skipped` if the window never got drawn.)
# SUGARPLUM_HARNESS_MODE=paired-mixed (goal 27) runs the paired workflow with both kinds of client on one compositor:
# Calculator on Apple's own SkyLight as above, and TextEdit on the SkyLight overlay over the Unix socket. Its prefix,
# prefix-mixed-skylight, has the overlay file on disk; Calculator still gets Apple's, because the dyld probe takes an image in
# the image list from the Big Sur cache even when a file exists at its path. Once both are ready it prints
# `SIDES calculator=mach textedit=socket`, or fails the run, because a pass would otherwise mean nothing. It prints
# `PASS|FAIL front LABEL expected=calculator|textedit pid=... wid=...` for the front window at level 0 after each switch
# (lists aw-<label>.json). Before the Caps Lock step, with Calculator raised from behind TextEdit, it types 4 + 5 = there
# (mixed-typed.png) and opens its View menu and dismisses it with a click in TextEdit, with an APPLE_SKYLIGHT_MENU and a
# `PASS|FAIL menu LABEL` line each. A FAIL does not stop the sequence, but the run then exits nonzero, as it does for a failed start, wrong sides or
# a changed stock dyld. The report and the APPLE_SKYLIGHT_* lines are printed as above; the result line does not require the
# menu steps above and does not change the exit status.
# SUGARPLUM_HARNESS_MODE=layout-de runs TextEdit only with the de layout and types q w e r t y space z shift+2.
# SUGARPLUM_HARNESS_MODE=calculator runs the standalone Calculator control.
# SUGARPLUM_HARNESS_MODE=textedit-windows checks group orders through the compositor's window list (#99): Shift+Cmd+T on the
# Cmd+T shows the Fonts panel (level 3) and a second Cmd+T hides it. Cmd+M, the save panel and the alert sheet are skipped
# (see the SKIP lines). It prints PASS or FAIL per step
# and fails on the first FAIL.
# Backs up the prior SkyLight/launchservicesd/compositor once, and copies the new launchservicesd
# log lines to $logs/launchservicesd.log. Runs on the VM from ~/sugarplum-work/stage.
set -Eeuo pipefail
umask 077
# calculator-apple-skylight: the routines Calculator asks for that the server still answers as unhandled (the list of the
# previous run). Any other `unhandled routine=` makes APPLE_SKYLIGHT_RESULT degraded. Shorten it as routines get handled.
apple_skylight_expected_unhandled=(GetNextToFrontProcess HWCaptureWindowListToIOSurface CopyBestManagedDisplayForRect)
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
mode=${SUGARPLUM_HARNESS_MODE:-paired}
layer=base
default_attempts=5
apple_calculator=0 # 1 in the modes that run Calculator on Apple's own SkyLight, through the Mach relay
if [[ $mode == calculator-apple-skylight || $mode == paired-mixed ]]; then
    apple_calculator=1
    layer=apple-skylight
    if [[ $mode == paired-mixed ]]; then layer=mixed-skylight; fi
    default_attempts=1 # one start, one sample at the deadline; the verdict lines read the first Calculator connection
    DPREFIX=${DPREFIX:-$work/prefix-$layer}
fi
export DPREFIX=${DPREFIX:-$work/prefix-calculator-vm}
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
aqua_prefix_ensure "$layer" "$DPREFIX"
if ((apple_calculator)); then
    # The helpers are installed by sugarplum-vm-apple-lsd.sh (just vm-test $mode runs it). Do not launch
    # an app into a prefix that has no launchservicesd job: the app would wait for it forever.
    for f in System/Library/LaunchDaemons/com.apple.coreservices.launchservicesd.plist System/Library/CoreServices/launchservicesd \
        usr/local/libexec/apple-launchservicesd.sh usr/lib/libsugarplum-layer-readback.dylib; do
        [[ -s $DPREFIX/$f ]] || { echo "ERROR: $DPREFIX/$f is missing: run this mode through sugarplum-vm-apple-lsd.sh (just vm-test $mode)" >&2; exit 1; }
    done
    if [[ $mode == calculator-apple-skylight ]]; then
        aqua_prefix_skylight_expect "$DPREFIX" || exit 1
    elif [[ ! -s $DPREFIX/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight ]]; then
        echo "ERROR: $DPREFIX has no SkyLight overlay, which TextEdit needs in $mode" >&2
        exit 1
    fi
fi
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
artifacts=${SUGARPLUM_HARNESS_NATIVE_EVENTS_ARTIFACTS:-$stage/native-events}
windowserver=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
logs=$(mktemp -d "$work/logs/native-events-$(date +%Y%m%d-%H%M%S).XXXXXX")
run=$(mktemp -d /tmp/aqua-paired-vm.XXXXXX)
sock=$run/windowserver.sock
echo "LOGS=$logs"
export SUDO_ASKPASS=$stage/vm-askpass.sh
# shellcheck source=harness/sugarplum-vm-backend.sh
source "$stage/sugarplum-vm-backend.sh"
ws_pid=
app_pids=()
window_up=0 # with apple_calculator: 1 once start_ready has seen Calculator's window
failed_checks=0 # paired-mixed: the FAIL lines so far; the run exits nonzero if there is one
keyboard_layout=${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-us}
if [[ $mode == layout-de ]]; then keyboard_layout=de; fi
lsd_candidates=("$DPREFIX/private/var/log/sugarplum-launchservicesd.log" "$DPREFIX/var/log/sugarplum-launchservicesd.log" "$DPREFIX/private/tmp/sugarplum-launchservicesd.log")
declare -A lsd_base=()
for f in "${lsd_candidates[@]}"; do
    if [[ -f $f ]]; then lsd_base[$f]=$(wc -l < "$f"); else lsd_base[$f]=0; fi
done
stock=/usr/local/libexec/darling/usr/lib/dyld
prior=$(stat -c '%y' "$stock")
ws=$logs/wayland.log
# One greppable line: is the app's window in the server's window list, on screen, drawn? (sugarplum-vm-apple-skylight.py)
apple_skylight_window_line() {
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" window "$1" "$logs"
}
# Informational: how many wakeups, event fetches and records the server had for Calculator (no verdict reads it).
apple_skylight_events_line() {
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" events "$1" "$logs"
}
# Informational: the frames the server published from Calculator's Mach window backings (no verdict reads it).
apple_skylight_backing_line() {
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" backing "$1" "$logs"
}
# Informational: how long Calculator took to draw after each press (no verdict reads it). Only in the mode where every click
# is on Calculator, because the log does not say which process a click went to.
apple_skylight_latency_line() {
    local pid
    [[ $mode == calculator-apple-skylight ]] || return 0
    pid=$(sed -nE 's/.*Mach connection pid=([0-9]+) .*bundle=com\.apple\.calculator .*/\1/p' "$1" | sed -n 1p)
    if [[ -z $pid ]]; then
        echo 'APPLE_SKYLIGHT_LATENCY none (no Mach connection logged)'
        return 0
    fi
    python3 -I "$stage/sugarplum-vm-input-latency.py" "$1" "$pid"
}
# Whether a menu of Calculator's is on screen in the window list saved under this label.
apple_skylight_menu_line() {
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" menu "$1" "$logs" --label "$2"
}
# The last line of the run: ok or degraded, and why. The menu steps are required if they were due: the window came up and
# the clicks are on. paired-mixed has none of them.
apple_skylight_result_line() {
    local args=() name
    for name in "${apple_skylight_expected_unhandled[@]}"; do args+=(--expect-unhandled "$name"); done
    if [[ $window_up != 1 ]]; then
        args+=(--startup-failed)
    elif [[ $mode == calculator-apple-skylight && ${SUGARPLUM_HARNESS_CALCULATOR_CLICKS:-1} != 0 ]]; then
        args+=(--require-menus)
    fi
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" result "$1" "$logs" "${args[@]}"
}
# Remove Calculator's saved window state, which AppKit restores at the next launch, from the prefix's home folder. Refuses a
# folder that is not inside $DPREFIX once links are followed. Call it while Darling is down.
apple_skylight_forget_windows() {
    local prefix saved
    [[ -n ${DPREFIX:-} ]] || { echo 'ERROR: DPREFIX is not set: not removing any saved window state' >&2; return 1; }
    prefix=$(cd -P -- "$DPREFIX" && pwd -P) || return 1
    saved="$prefix/Users/$(id -un)/Library/Saved Application State"
    [[ -d $saved ]] || return 0
    saved=$(cd -P -- "$saved" && pwd -P) || return 1
    if [[ $saved != "$prefix"/?* ]]; then
        echo "ERROR: $saved is not inside $prefix: not removing any saved window state" >&2
        return 1
    fi
    rm -rf -- "$saved/com.apple.calculator.savedState"
}
# The report on Calculator on Apple's SkyLight, from the compositor's and the relay's logs and the app's output.
apple_skylight_report() {
    local report=$logs/apple-skylight-report.txt wslog=$logs/windowserver.log app=$logs/calculator-1/app.log
    local overlay='the Rust overlay must be absent from the prefix'
    if [[ $mode == paired-mixed ]]; then overlay='the prefix has the Rust overlay, for TextEdit'; fi
    {
        echo "== connection"
        grep -E 'Mach (connection|application)' "$wslog" | head -5 || echo "(no Mach connection logged)"
        echo "== routines in first-use order: name id outcome count (answered=from state, stored=kept on the connection, provisional=stand-in, unhandled)"
        grep -oE 'mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+ outcome=[a-z]+' "$wslog" | awk '
            { key=$2" "$3" "$4; if (!(key in n)) order[++k]=key; n[key]++ }
            END { for (i=1;i<=k;i++) printf "  %s x%d\n", order[i] "", n[order[i]] }
            ' | sed -E 's/routine=//; s/id=//; s/outcome=//' || true
        grep -oE 'unhandled routine=[A-Za-z0-9_]+ id=[0-9]+' "$wslog" | sort -u | sed 's/^/  (first call) /' || true
        echo "== how the app ended: ${app_end:-unknown}"
        if [[ -f $app ]]; then
            echo "-- crash trace (anchored on [crash_trace] signal= and its frames)"
            grep -E '^\[crash_trace\] (signal=|rip=|pc |#[0-9]+:)' "$app" | head -40 || true
            echo "-- app.log tail"
            tail -n 40 "$app"
        fi
        echo "== which SkyLight the app loaded (dyld image lines; $overlay)"
        grep -E 'dyld: loaded:.*(SkyLight|WatchdogClient)' "$app" 2>/dev/null || echo "(no SkyLight/WatchdogClient dyld line in app.log)"
        local sky=$DPREFIX/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
        ls -l "$sky/SkyLight" "$sky/SkyLightStock" 2>&1 || true
        echo "== where the app was stuck at the deadline (gdb sample taken before the kill, thread 1 is the main thread; raw frames"
        echo "   on the VM, symbolize them on the Mac with harness/tools/symbolize-frames.py <this report or stack.log>)"
        for dir in "$logs"/calculator-*/; do
            [[ -f $dir/stack.log ]] || continue
            echo "-- $dir"
            awk '/^=== Thread /{n++} n==1' "$dir/stack.log" | head -60
            echo "-- thread states"
            cat "$dir/threads.log" 2>/dev/null || true
        done
        echo "== the compositor's window list at the deadline (aw-*.json: number, owner_pid, bounds, level, ordered_in, title)"
        for f in "$logs"/aw-*.json; do
            [[ -f $f ]] || continue
            echo "-- ${f##*/}"
            python3 -I -c 'import json,sys
d=json.load(open(sys.argv[1]))
print("   %d windows, %d not ordered in, %d not on screen" % (d["count"], sum(not w["ordered_in"] for w in d["windows"]), sum(not w["onscreen"] for w in d["windows"])))
for w in d["windows"]:
    b=w["bounds"]; print("   #%d pid=%d conn=%#x level=%d %dx%d@%d,%d ordered_in=%s onscreen=%s tags=%s title=%r" % (w["number"],w["owner_pid"],w["connection"],w["level"],b["w"],b["h"],b["x"],b["y"],w["ordered_in"],w["onscreen"],w["tags"],w["title"]))' "$f" || true
        done
        echo "== presenter and frames (the readback library's connection and what it committed, per window)"
        grep -E 'presenter (attached|refused)|presenter message refused' "$wslog" | head -5 || echo "(no presenter attached)"
        grep -E 'SLSCreateLayerContext|SLSSetWindowLayerContext|presenter|frame presented' "$logs"/calculator-*/layer-readback.log 2>/dev/null | head -8 || true
        grep -ohE 'frame presented wid=[0-9]+' "$logs"/calculator-*/layer-readback.log 2>/dev/null | sort | uniq -c | sed 's/^/   frames: /' || true
        grep -c 'frame presented' "$logs"/calculator-*/layer-readback.log 2>/dev/null | sed 's/^/   total frame lines (per log): /' || true
        echo "   screenshots: $(ls "$logs"/apple-skylight-*.png 2>/dev/null | tr '\n' ' ')"
        apple_skylight_window_line "$wslog"
        echo "== window life in the server log (created / released / disconnected, in order)"
        grep -E 'window (created|released)|client disconnected|Mach connection' "$wslog" | tail -n 30 || true
        echo "== display system state: how often and how answered (full = the state, unchanged = empty)"
        grep -oE 'display system state pid=[0-9]+ cached_seed=[0-9]+ seed=[0-9]+ answer=[a-z]+' "$wslog" | sed -E 's/ pid=[0-9]+//' | sort | uniq -c || true
        echo "== every client of the relay, by pid (the server's own view; names are from the connection lines and the deadline process list)"
        local pids pid procs
        procs=$(ls "$logs"/calculator-*/failed-processes.txt 2>/dev/null | head -1 || true)
        pids=$(grep -oE 'mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+' "$wslog" | sed -E 's/.* pid=//' | sort -un)
        for pid in $pids; do
            echo "-- pid $pid: $(grep -E "Mach (connection|application).* pid=$pid( |\$)" "$wslog" | head -2 | tr '\n' ' ')"
            [[ -z $procs ]] || grep -E "^ *$pid " "$procs" | head -1 | sed 's/^/   process: /' || true
            grep -E "mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=$pid " "$wslog" | grep -oE 'routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+ outcome=[a-z]+' \
                | sed -E 's/ pid=[0-9]+//' | awk '{ k=$0; if (!(k in n)) o[++c]=k; n[k]++ } END { for (i=1;i<=c;i++) printf "   %s x%d\n", o[i], n[o[i]] }'
        done
        [[ -n $pids ]] || echo "(no Mach client sent a routine)"
        echo "== helper processes (a helper has no section of its own in the server log unless it is a relay client, above)"
        helper_section() {
            local name=$1 pattern=$2 log=$3
            echo "-- $name"
            if [[ -n $procs ]] && grep -Eq "$pattern" "$procs"; then
                echo "   running at the deadline: $(grep -E "$pattern" "$procs" | head -1)"
            elif [[ -n $procs ]]; then
                echo "   NOT running at the deadline"
            else
                echo "   (no deadline process list: the app started or ended without the failed-start sample)"
            fi
            if [[ -f $log ]]; then tail -n 25 "$log" | sed 's/^/   | /'; else echo "   (no log at $log)"; fi
        }
        helper_section launchservicesd '/CoreServices/launchservicesd|apple-launchservicesd' "$DPREFIX/var/log/apple-launchservicesd.stderr"
        helper_section 'RunningBoard (the empty RunningBoard library only in this mode; no sugarplum-runningboardd job)' 'sugarplum-runningboardd' "$DPREFIX/var/log/apple-runningboardd.stderr"
        helper_section 'lsd (not started in this mode)' '/usr/libexec/lsd' "$DPREFIX/var/log/apple-db.stderr"
        echo "-- launchservicesd lines the run copied: $(wc -l < "$logs/launchservicesd.log" 2>/dev/null || echo 0)"
        tail -n 20 "$logs/launchservicesd.log" 2>/dev/null || true
        echo "== last 30 relay lines"
        tail -n 30 "$logs/mach-relay.log" 2>/dev/null || echo "(no relay log)"
    } > "$report" 2>&1
    cat "$report"
}
cleanup() {
    local rc=$?
    trap - EXIT
    if [[ $(aqua_backend) == drm ]]; then
        for pid in "${app_pids[@]}"; do
            kill -TERM "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        done
        aqua_backend_restore || rc=1
        if [[ -n $ws_pid ]]; then
            kill -KILL "$ws_pid" 2>/dev/null || true
            wait "$ws_pid" 2>/dev/null || true
        fi
    else
        for pid in "${app_pids[@]}" "$ws_pid"; do
            if [[ -n $pid ]]; then
                kill -TERM "$pid" 2>/dev/null || true
                wait "$pid" 2>/dev/null || true
            fi
        done
    fi
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1 || true
    for f in "${lsd_candidates[@]}"; do
        if [[ -f $f ]]; then tail -n "+$((lsd_base[$f] + 1))" "$f" >> "$logs/launchservicesd.log" 2>/dev/null || true; fi
    done
    rm -f "$sock"
    rmdir "$run"
    if [[ -f $ws ]]; then
        while read -r owner wid; do
            backing=/tmp/sugarplum/surfaces/$owner-$wid.shm
            if [[ -f $backing && -O $backing ]]; then rm -- "$backing"; fi
        done < <(sed -nE 's/.*window (created|flushed) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$ws" | sort -u)
    fi
    if ((apple_calculator)); then
        cp -f "$DPREFIX$relay_errlog" "$logs/relay-launchd.log" 2>/dev/null || true
        # The job's plist does not stay in the prefix: its socket is gone with this run.
        relay_remove "$DPREFIX"
        apple_skylight_report || true
    fi
    after=$(stat -c '%y' "$stock")
    printf 'Stock dyld mtime before=%s after=%s\n' "$prior" "$after" | tee -a "$logs/setup.log"
    [[ $prior == "$after" ]] || rc=1
    for name in calculator textedit; do
        for dir in "$logs/$name"-*/; do
            [[ -d $dir ]] || continue
            attempt_path=${dir%/}
            echo "ATTEMPT=${attempt_path##*-}" >> "$logs/$name.log"
            cat "$dir/app.log" >> "$logs/$name.log"
            if [[ -f $dir/skylight.log ]]; then cat "$dir/skylight.log" >> "$logs/$name-skylight.log"; fi
        done
    done
    if ((rc)); then
        tail -n 6 "$logs/setup.log" || true
    fi
    if ((apple_calculator)); then
        apple_skylight_events_line "$logs/windowserver.log" | tee -a "$logs/apple-skylight-report.txt" || true
        apple_skylight_backing_line "$logs/windowserver.log" | tee -a "$logs/apple-skylight-report.txt" || true
        apple_skylight_latency_line "$logs/windowserver.log" | tee -a "$logs/apple-skylight-report.txt" || true
        apple_skylight_result_line "$logs/windowserver.log" | tee -a "$logs/apple-skylight-report.txt" || true
    fi
    exit "$rc"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
exec > >(tee "$logs/harness.log") 2>&1
sudo -A -v
timeout -k 2 10 darling shutdown </dev/null > "$logs/setup.log" 2>&1 || true
echo "SUGARPLUM_HARNESS_MODE=$mode SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=$keyboard_layout SUGARPLUM_HARNESS_BACKEND=$(aqua_backend)"
backup=${SUGARPLUM_HARNESS_NATIVE_EVENTS_BACKUP:-$work/backup-pre-native-events}
sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight
lsd=System/Library/CoreServices/launchservicesd
if [[ ! -d $backup ]]; then
    mkdir -p "$backup"
    cp -p "$DPREFIX/$sky" "$backup/SkyLight"
    cp -p "$DPREFIX/$lsd" "$backup/launchservicesd"
    if [[ -f $windowserver ]]; then
        cp -p "$windowserver" "$backup/sugarplum-windowserver"
    elif [[ $windowserver == "$work/bin/sugarplum-windowserver" && -f $work/bin/aqua-windowserver ]]; then
        cp -p "$work/bin/aqua-windowserver" "$backup/aqua-windowserver"
    fi
    echo "Backed up prior overlays to $backup"
fi
if [[ $mode != calculator-apple-skylight && -f $artifacts/SkyLight ]]; then install -m 0755 "$artifacts/SkyLight" "$DPREFIX/$sky"; fi
if [[ -f $artifacts/launchservicesd ]]; then install -m 0755 "$artifacts/launchservicesd" "$DPREFIX/$lsd"; fi
if [[ -f $artifacts/sugarplum-windowserver ]]; then install -m 0755 "$artifacts/sugarplum-windowserver" "$windowserver"; fi
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
darling_setup() {
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
# The relay connects to the compositor as launchd loads its job, so Darling boots after the compositor when there is one.
if ((!apple_calculator)); then darling_setup; else
    apple_skylight_forget_windows
    # The images of launchservicesd, from the same list: the relay tells it which app is in front.
    relay_install "$DPREFIX" "$sock" "$logs/mach-relay.log" "$(paste -sd: "$probe/calculator-boundary-selection.txt")"
fi
aqua_backend_enter "$logs/compositor.pid"
SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT="$keyboard_layout" SUGARPLUM_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug aqua_backend_exec "$windowserver" --socket "$sock" --width 1280 --height 800 > "$ws" 2>&1 &
ws_pid=$!
echo "$ws_pid" > "$logs/compositor.pid"
start_checks=50
if [[ $(aqua_backend) == drm ]]; then start_checks=75; fi
for ((i=0; i<start_checks; i++)); do
    grep -q "$(aqua_backend_started_pattern)" "$ws" && break
    kill -0 "$ws_pid"
    sleep .2
done
test -S "$sock"
if ((apple_calculator)); then
    darling_setup
    relay_wait "$logs/mach-relay.log" || { echo "the relay did not start (see relay-launchd.log)"; exit 1; }
fi
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
if ((apple_calculator)); then
    # shellcheck disable=SC2034 # read by launch() in sugarplum-vm-apps.sh
    launch_readback=1
    export SUGARPLUM_HARNESS_APP_LOG=${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}
    private=/System/Library/PrivateFrameworks
    calc=$calc:$private/SkyLight.framework/Versions/A/SkyLight:$private/WatchdogClient.framework/Versions/A/WatchdogClient
fi
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# The host's Darling processes (pid, parent, state, command) at this moment: which helpers run and under which pid.
snapshot_processes() {
    ps -eo pid=,ppid=,stat=,args= | grep -E 'mldr|launchservicesd|runningboard|/lsd|sugarplum-mach-relay|darlingserver|launchd' | grep -v grep > "$1" || true
}
# With apple_calculator: the window list as the compositor holds it (OP_WINDOW_LIST, written next to the screenshots as
# $logs/aw-<label>.json) and a screenshot ($logs/apple-skylight-<label>.png), so the run shows the windows WindowServer has
# for the app.
snapshot_windows_and_screen() {
    local label=$1
    timeout -k 2 12 python3 -I "$stage/sugarplum-vm-window-list.py" "$sock" "aw-$label.json" --timeout 8 || echo "window list unavailable ($label)"
    aqua_snap "$sock" "apple-skylight-$label" || echo "screenshot unavailable ($label)"
}
# SUGARPLUM_HARNESS_COMPOSITOR_EXIT=1: once the window is drawn, stop the compositor, wait 3 s and say whether the app (the
# `timeout ... darling shell` job that launch() started, which ends with the app) is still running. A write of the readback
# library to the gone compositor's socket must fail with EPIPE, not kill the app with SIGPIPE: SO_NOSIGPIPE under Darling.
apple_skylight_compositor_exit() {
    local line survives=no pid i state
    line=$(apple_skylight_window_line "$logs/windowserver.log")
    if [[ $line != *' drawn=yes '* ]]; then
        echo 'APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=skipped (the window was not drawn)'
        return 0
    fi
    echo "stopping the compositor (pid $ws_pid) to see whether the app survives"
    kill -TERM "$ws_pid" 2>/dev/null || true
    # The compositor is this shell's child: it stays a zombie (kill -0 succeeds) until it is waited for.
    for ((i = 0; i < 20; i++)); do
        state=$(ps -o stat= -p "$ws_pid" 2>/dev/null || true)
        [[ -z $state || $state == Z* ]] && break
        sleep .25
    done
    kill -KILL "$ws_pid" 2>/dev/null || true
    wait "$ws_pid" 2>/dev/null || true
    sleep 3
    for pid in "${app_pids[@]}"; do
        if kill -0 "$pid" 2>/dev/null; then survives=yes; else survives=no; break; fi
    done
    echo "APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=$survives"
}
capture_startup() {
    local label=$1 host_pid
    tail -n "+$first_line" "$ws" > "$attempt_dir/$label-wayland.log"
    grep -E 'window (created|shaped|flushed|moved|ordered|released) ' "$attempt_dir/$label-wayland.log" > "$attempt_dir/$label-windows.log" || true
    [[ $label != ready ]] || return 0
    if ((apple_calculator)); then
        snapshot_processes "$attempt_dir/$label-processes.txt"
        snapshot_windows_and_screen "$label"
    fi
    aqua_snap "$sock" "$name-$attempt/$label" || echo "Screenshot unavailable for $name $label"
    [[ $label == failed ]] || return 0
    host_pid=$(ps -eo pid=,comm=,args= | awk -v exe="/Volumes/SystemRoot$executable" '$2=="mldr" && $3==exe {pid=$1} END {print pid}')
    if [[ -n $host_pid ]]; then
        ps -L -p "$host_pid" -o pid,tid,stat,wchan:32 > "$attempt_dir/threads.log" || true
        timeout -k 2 16 sudo -A gdb -q -nx -batch -x "$stage/sugarplum-vm-lock-sample.gdb" -p "$host_pid" > "$attempt_dir/stack.log" 2>&1 || true
    fi
}
start_ready() {
    local name=$1 executable=$2 images=$3 frame=$4 pid attempt first_line attempt_dir app_name owner started elapsed slow deadline next_sample
    app_name=${executable##*/}
    for ((attempt=1; attempt<=${SUGARPLUM_HARNESS_ATTEMPTS:-$default_attempts}; attempt++)); do
        attempt_dir=$logs/$name-$attempt
        mkdir "$attempt_dir"
        first_line=$(( $(wc -l < "$ws") + 1 ))
        deadline=0
        startup_budget "$name" "$attempt"
        next_sample=1000000
        started=$EPOCHREALTIME
        launch "$name" "$executable" "$images"
        pid=${app_pids[-1]}
        slow=0
        while :; do
            elapsed=$(( ${EPOCHREALTIME/./} - ${started/./} ))
            if owner=$(ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"); then
                echo "READY $name attempt=$attempt pid/wid=$owner start=$started end=$EPOCHREALTIME elapsed_us=$elapsed"
                capture_startup ready
                if [[ $name == calculator ]]; then
                    read -r calc_pid calc_wid <<< "$owner"
                else
                    read -r text_pid text_wid <<< "$owner"
                fi
                return 0
            fi
            kill -0 "$pid" 2>/dev/null || break
            kill -0 "$ws_pid" 2>/dev/null || break
            if ((elapsed >= next_sample)); then
                startup_budget "$name" "$attempt"
                next_sample=$((elapsed + 1000000))
            fi
            ((elapsed < deadline * 1000000)) || break
            if ((elapsed >= 12000000 && !slow)); then
                slow=1
                echo "SLOW $name attempt=$attempt at=$EPOCHREALTIME"
                capture_startup slow
            fi
            sleep .25
        done
        echo "FAILED $name attempt=$attempt start=$started end=$EPOCHREALTIME"
        capture_startup failed
        kill -TERM "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        unset 'app_pids[-1]'
    done
    return 1
}
calculator_position() {
    sed -nE "s/.*window flushed pid=$calc_pid wid=$calc_wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$ws" | tail -1
}
wait_pattern() {
    local regexp=$1 count=$2
    for ((i=0; i<count; i++)); do
        grep -Eq "$regexp" "$ws" && return 0
        kill -0 "$ws_pid" || return 1
        for pid in "${app_pids[@]}"; do kill -0 "$pid" || return 1; done
        sleep .25
    done
    printf 'Timed out waiting for %s\n' "$regexp"
    return 1
}
mouse() {
    aqua_input 18 mouse "$ws" "$@"
}
keys() {
    aqua_input 10 keys "$@"
}
# paired-mixed only (nothing in the other modes): check that the front window at level 0 is the expected app's. Polls fresh
# window lists ($logs/aw-<label>.json) for about 5 s. The list client allows a label at most 15 characters.
check_front() { # LABEL calculator|textedit
    [[ $mode == paired-mixed ]] || return 0
    local label=$1 expected=$2 want=$text_pid front pid=none wid=none i
    if [[ $expected == calculator ]]; then want=$calc_pid; fi
    for ((i = 0; i < 10; i++)); do
        if python3 -I "$stage/sugarplum-vm-window-list.py" "$sock" "aw-$label.json" --timeout 2 > /dev/null \
            && front=$(python3 -I "$stage/sugarplum-vm-window-state.py" front "$logs/aw-$label.json"); then
            read -r pid wid <<< "$front"
            if [[ $pid == "$want" ]]; then
                echo "PASS front $label expected=$expected pid=$pid wid=$wid"
                return 0
            fi
        fi
        sleep .5
    done
    echo "FAIL front $label expected=$expected pid=$pid wid=$wid"
    failed_checks=$((failed_checks + 1))
    aqua_snap "$sock" "front-fail-$label" || echo "screenshot unavailable (front-fail-$label)"
}
# paired-mixed: save the window list and a screenshot under the label, and check whether a menu of Calculator's is on screen.
check_menu() { # LABEL yes|no
    local label=$1 expected=$2 line
    snapshot_windows_and_screen "$label"
    line=$(apple_skylight_menu_line "$logs/windowserver.log" "$label") || true
    echo "$line"
    if [[ $line == *" onscreen=$expected "* ]]; then
        echo "PASS menu $label expected=$expected"
    else
        echo "FAIL menu $label expected=$expected"
        failed_checks=$((failed_checks + 1))
    fi
}
# Click Calculator where TextEdit does not cover it: TextEdit at (118,54), 586x476, leaves only the top 3 points of
# Calculator at (171,51), 232x321, visible, so a click on its buttons would hit TextEdit.
raise_calculator() {
    mouse "$((calc_x+116)),$((calc_y+1))"
}
if [[ $mode == calculator-apple-skylight ]]; then
    # Exploratory: whatever Calculator does, the report says. Give it time to ask for routines, then record the end.
    if start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*size=232x321'; then
        window_up=1
    else
        echo 'Calculator did not show its window on Apple SkyLight (expected while routines are missing)'
    fi
    # Click 2 + 3 = like the standalone control does (the window is 232x321 points at calculator_position; the centres are
    # the button grid: columns 87, 145, 203, rows 249 and 297, measured on review-fixes/native-events-20261221-215035.996LL6/
    # apple-skylight-deadline.png). Only when the window is up; informational, a failing click does not fail the run.
    if [[ ${SUGARPLUM_HARNESS_CALCULATOR_CLICKS:-1} != 0 && $window_up == 1 ]]; then
        aqua_backend_maximize || true
        sleep 1
        calc_x= calc_y=
        read -r calc_x calc_y <<< "$(calculator_position)" || true
        if [[ -n $calc_x ]]; then
            for button in 87,249 203,249 145,249 203,297; do
                mouse "$((calc_x + ${button%,*})),$((calc_y + ${button#*,}))" || echo "Calculator click $button failed"
                sleep .4
            done
            sleep 1
            aqua_snap "$sock" apple-skylight-result || true
        else
            echo 'Calculator clicks skipped: no window position in the compositor log'
        fi
        # Escape clears the display, then 4 + 5 = by keyboard. Informational like the clicks.
        if keys 1 -1 5 -5 42 13 -13 -42 6 -6 13 -13; then sleep 1; else echo 'Calculator typing failed'; fi
        aqua_snap "$sock" apple-skylight-typed || true
        # Open the View menu and choose Scientific, then open it again and choose Basic, by the places the titles and items
        # have on a 1280-point desktop. The labels are MENU_STEPS of sugarplum-vm-apple-skylight.py, which has what each must
        # show.
        for step in 245,12:menu-open 266,59:menu-chosen 245,12:menu-reopened 260,36:menu-basic; do
            mouse "${step%:*}" || echo "Calculator menu click ${step%:*} failed"
            sleep 1.5
            snapshot_windows_and_screen "${step#*:}"
            apple_skylight_menu_line "$logs/windowserver.log" "${step#*:}" || true
        done
    fi
    sleep 8
    snapshot_windows_and_screen deadline
    [[ -f $logs/calculator-1/failed-processes.txt ]] || snapshot_processes "$logs/calculator-1/failed-processes.txt"
    app_end=running
    for pid in "${app_pids[@]}"; do
        if ! kill -0 "$pid" 2>/dev/null; then
            wait "$pid" 2>/dev/null && app_end='exited 0' || app_end="exited rc=$?"
        fi
    done
    echo "Calculator: $app_end"
    if [[ ${SUGARPLUM_HARNESS_COMPOSITOR_EXIT:-0} == 1 ]]; then apple_skylight_compositor_exit; fi
    exit 0
fi
if [[ $mode == calculator ]]; then
    start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*size=232x321'
    aqua_backend_maximize
    sleep 1
    calc_pos=$(calculator_position)
    read -r calc_x calc_y <<< "$calc_pos"
    mouse "$((calc_x+179)),$((calc_y+45))"
    keys 3 -3 42 13 -13 -42 4 -4 13 -13
    sleep .6
    aqua_snap "$sock" calculator-result
    for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
    echo 'Completed standalone Calculator input sequence'
    exit 0
fi
if [[ $mode == layout-de ]]; then
    start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
    aqua_backend_maximize
    sleep 1
    mouse 500,185
    keys 16 -16 17 -17 18 -18 19 -19 20 -20 21 -21 57 -57 44 -44 42 3 -3 -42
    sleep .6
    aqua_snap "$sock" layout-de-typed
    for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
    echo 'Completed layout-de typing sequence'
    exit 0
fi
if [[ $mode == textedit-windows ]]; then
    start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
    aqua_backend_maximize
    sleep 1
    doc_wid=$text_wid
    echo "TextEdit pid=$text_pid document wid=$doc_wid"
    wl_count=0
    wl_file=
    # Write the compositor's window list to $logs/windows-N.json (OP_WINDOW_LIST) and remember its path.
    fetch_windows() {
        wl_count=$((wl_count + 1))
        wl_file=$logs/windows-$wl_count.json
        python3 -I "$stage/sugarplum-vm-window-list.py" "$sock" "windows-$wl_count.json" --timeout 8 > /dev/null && [[ -s $wl_file ]]
    }
    wstate() {
        python3 -I "$stage/sugarplum-vm-window-state.py" "$@" --pid "$text_pid" "$wl_file"
    }
    step_fail() {
        echo "FAIL $1"
        fetch_windows || true
        aqua_snap "$sock" "tw-fail-$wl_count" || true
        exit 1
    }
    # wait_for DESCRIPTION SECONDS COMMAND...: poll fresh window lists until COMMAND (a function here, so it can set
    # variables) succeeds. Prints PASS, or FAIL and exits when the time is up or TextEdit or the compositor died.
    wait_for() {
        local what=$1 limit=$2 end pid
        shift 2
        end=$((SECONDS + limit))
        while :; do
            kill -0 "$ws_pid" 2> /dev/null || step_fail "$what: the compositor died"
            for pid in "${app_pids[@]}"; do kill -0 "$pid" 2> /dev/null || step_fail "$what: TextEdit is not running"; done
            if fetch_windows && "$@"; then
                echo "PASS $what"
                return 0
            fi
            ((SECONDS < end)) || step_fail "$what (timed out after ${limit}s)"
            sleep .5
        done
    }
    doc_on_screen() { wstate present --wid "$doc_wid"; }
    # The Fonts panel: a window that is new since the document. Its level is reported.
    panel_appeared() {
        local line
        line=$(wstate new --known "$doc_wid" | head -n 1) || return 1
        [[ -n $line ]] || return 1
        read -r panel_wid _ <<< "$line"
        echo "Fonts panel window $panel_wid level $(wstate level --wid "$panel_wid") (3 expected, floating)"
    }
    panel_gone() { ! wstate present --wid "$panel_wid"; }
    wait_for 'the document window is on screen' 20 doc_on_screen
    mouse 500,185
    keys 30 -30 48 -48 46 -46
    sleep .6
    aqua_snap "$sock" tw-1-typed
    echo 'SKIP Cmd+M: minimizing does not work under Darling yet (CoreDockMinimizeItems fails and nothing orders the window out)'
    echo "SKIP Cmd+W save panel: it needs ViewBridge's NSRemoteView, which Darling stubs"
    echo 'SKIP alert sheet (Shift+Cmd+T): TextEdit stops at file coordination (filecoordinationd crashed) before showing it'
    # (b) The Fonts panel, ordered in and out with a group order (its level is set in the same transaction).
    keys 125 20 -20 -125
    wait_for 'Cmd+T shows the Fonts panel' 25 panel_appeared
    aqua_snap "$sock" tw-4-fonts-panel
    keys 125 20 -20 -125
    # Known failure (#100): under Darling AppKit sends no group order for the panel (its transaction only sets the level),
    # so the second Cmd+T does not take it off screen. Make this a wait_for again when #100 is fixed.
    sleep 3
    if fetch_windows && panel_gone; then
        echo 'PASS Cmd+T again takes the Fonts panel off screen'
    else
        echo 'KNOWN Cmd+T again does not take the Fonts panel off screen: AppKit sends no group order for it under Darling (#100)'
    fi
    aqua_snap "$sock" tw-5-fonts-closed
    for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
    echo 'PASS TextEdit is still running'
    echo 'Completed textedit-windows sequence'
    exit 0
fi
# launch_readback=0: the readback library is for an app on Apple's SkyLight, which TextEdit never is here.
launch_readback=0 start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*size=232x321'
aqua_backend_maximize
sleep 1
echo "Both windows ready, TextEdit pid=$text_pid wid=$text_wid"
if [[ $mode == paired-mixed ]]; then
    window_up=1
    relay_sides "$logs/windowserver.log" "$calc_pid" "$text_pid" || { echo 'FAIL sides: Calculator must be on the Mach relay and TextEdit on the socket'; exit 1; }
    check_front both-ready calculator
fi
calc_pos=$(calculator_position)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 2 -2 42 13 -13 -42 2 -2 13 -13
# Hold right Shift in Calculator, switch apps, then type and release in TextEdit.
aqua_input 18 keys --pointer-log "$ws" 54 500,185 30 -30 16 -16 22 -22 30 -30 -54
sleep .6
aqua_snap "$sock" held-shift
check_front held-shift textedit
# Undo the typing before leaving TextEdit: it autosaves unsaved changes when it is deactivated, which fails under Darling
# (#105) with an alert in front of everything and a document that no longer closes without a save panel. For the same reason
# every switch to Calculator comes before the typing below, whose undo is followed by the close.
keys 125 44 -44 -125
raise_calculator
check_front strip-click calculator
if [[ $mode == paired-mixed ]]; then aqua_snap "$sock" calculator-raised || echo 'screenshot unavailable (calculator-raised)'; fi
if [[ $mode == paired-mixed ]]; then
    # In Calculator, over TextEdit's window: Escape, 4 + 5 =, then open the View menu and dismiss it with a click in
    # TextEdit's text. That leaves TextEdit in front with nothing typed, so raise Calculator again for Caps Lock.
    keys 1 -1 5 -5 42 13 -13 -42 6 -6 13 -13
    sleep 3 # after 1 s the display could still be blank
    aqua_snap "$sock" mixed-typed || echo 'screenshot unavailable (mixed-typed)'
    mouse 245,12
    sleep 1.5
    check_menu mixed-menu-open yes
    mouse 600,400
    sleep 1.5
    check_menu mixed-menu-gone no
    mouse 500,185
    check_front mixed-text textedit
    raise_calculator
fi
# Enable Caps Lock in Calculator, then type in TextEdit without toggling it there.
keys 58 -58
mouse 500,185
check_front caps-lock textedit
keys 30 -30 16 -16 22 -22 30 -30
sleep .6
aqua_snap "$sock" caps-lock
keys 58 -58 14 -14 14 -14 14 -14 14 -14
mouse 500,185
keys 30 -30 16 -16 22 -22 30 -30 57 -57 20 -20 18 -18 45 -45 20 -20
sleep .6
aqua_snap "$sock" typed
mouse 702,528,784,596
wait_pattern "window flushed pid=$text_pid wid=$text_wid .*size=6[3-9][0-9]x5[0-9][0-9]" 36
sleep .6
aqua_snap "$sock" resized
keys 125 44 -44 -125
mouse 132,68
wait_pattern "window released pid=$text_pid wid=$text_wid" 36
aqua_snap "$sock" closed
calc_pos=$(calculator_position)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 3 -3 42 13 -13 -42 4 -4 13 -13
if [[ $mode == paired-mixed ]]; then sleep 3; else sleep .6; fi # as for mixed-typed
aqua_snap "$sock" calculator-return
if [[ $mode == paired-mixed ]]; then snapshot_windows_and_screen deadline; fi
for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
if [[ $mode == paired-mixed ]]; then
    app_end=running
    if ((failed_checks)); then
        echo "paired-mixed: $failed_checks check(s) failed (see the FAIL lines)"
        exit 1
    fi
fi
echo 'Completed paired input, resize, close, and Calculator return sequence'
