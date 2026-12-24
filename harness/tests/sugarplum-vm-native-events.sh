#!/usr/bin/env bash
# TextEdit and Calculator on Apple's own SkyLight against our compositor, in prefix-apple-skylight (the apple-skylight layer: no
# SkyLight of ours). The Mach relay job (sugarplum-vm-relay.sh) carries their messages, the readback library presents their
# pixels, and SkyLight and WatchdogClient are in their image lists. Run it through sugarplum-vm-apple-lsd.sh (just vm-test MODE),
# which prepares the prefix and its launchservicesd.
#
# SUGARPLUM_HARNESS_MODE:
#   paired (default)  both apps: typing, a held Shift and Caps Lock across the apps, resize, close, and back to Calculator.
#     Once both are ready it prints `SIDES calculator=mach textedit=mach`, or fails the run. It prints
#     `PASS|FAIL front LABEL expected=calculator|textedit pid=... wid=...` for the front window at level 0 after each switch
#     (lists aw-<label>.json). Before the Caps Lock step, with Calculator raised from behind TextEdit, it types 4 + 5 = there
#     (calculator-typed.png) and opens its View menu and dismisses it with a click in TextEdit, with an APPLE_SKYLIGHT_MENU and
#     a `PASS|FAIL menu LABEL` line each. A FAIL does not stop the sequence, but the run then exits nonzero.
#   calculator  Calculator alone. It clicks 2, +, 3 and = and takes apple-skylight-result.png (5), then types Escape, 4, Shift+=
#     (plus), 5 and = and takes apple-skylight-typed.png (9). Then it clicks View in the menu bar and the menu's Scientific item
#     (labels menu-open and menu-chosen), then View again and Basic (menu-reopened and menu-basic), which opens the menu a
#     second time in the window it already has and brings Calculator back to 232x321. After each click it takes
#     apple-skylight-<label>.png with the window list and prints
#     `APPLE_SKYLIGHT_MENU label=<label> onscreen=yes|no|unknown wid=... size=...`: whether a window of Calculator's at level
#     101, a menu, is on screen, which must be yes, no, yes, no. A click, key or menu that fails shows in the result line and
#     the screenshots but does not change the exit status; a Calculator that does not start or is gone at the end does.
#     SUGARPLUM_HARNESS_CALCULATOR_CLICKS=0 skips all of it, and the menus are then not required.
#     SUGARPLUM_HARNESS_COMPOSITOR_EXIT=1 (opt-in) then stops the compositor once the window is drawn, waits 3 s and prints
#     `APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=yes|no` from whether the app is still running: what a write to the gone
#     compositor's socket does under Darling (SO_NOSIGPIPE), seen from outside. (`skipped` if the window never got drawn.)
#   layout-de  TextEdit alone with the de layout: types q w e r t y space z shift+2.
#   textedit-windows  TextEdit alone: Cmd+T shows the Fonts panel (level 3) and a second Cmd+T hides it, checked through the
#     compositor's window list (#99). Cmd+M, the save panel and the alert sheet are skipped (see the SKIP lines). It prints PASS
#     or FAIL per step and fails on the first FAIL. On winit it stops KDE from taking the shortcuts meanwhile.
# The other modes use the keyboard layout of SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT (default us).
#
# Each app gets one start: a failed one fails the run (SUGARPLUM_HARNESS_ATTEMPTS allows more). Before Darling starts, the
# runner removes the apps' saved window state from the prefix: a run ends by killing them, and AppKit would open the next
# Calculator in the mode and size the last run left it in, and TextEdit with no window at all.
#
# Every run writes $logs/apple-skylight-report.txt (connections and bundle ids, every routine in first-use order with counts and
# outcome, how the apps ended with the crash-trace backtrace, the last 30 relay lines) and ends with lines from
# sugarplum-vm-apple-skylight.py. For each app of the mode:
# `APPLE_SKYLIGHT_WINDOW app=... visible=... drawn=yes|no frames=N wid=... size=... ordered_in=... onscreen=...` (in the report;
# `drawn=yes` needs a frame the server accepted for that window in this run and the compositor's texture upload of it), and two
# informational ones: `APPLE_SKYLIGHT_EVENTS app=... wakes=N fetches=N records=N`, how many wakeups, event fetches and records
# the server had for it, and `APPLE_SKYLIGHT_BACKING app=... windows=N frames=N opaque=yes|no`, how many frames the server
# published from its Mach window backings and whether any had a visible pixel. In the modes with one app,
# `APPLE_SKYLIGHT_LATENCY pid=P presses=N answered=N median_ms=N max_ms=N slow=N no_frame=N` (informational, from
# sugarplum-vm-input-latency.py) says how long the app took to draw after each key and left button press. The very last line is
# `APPLE_SKYLIGHT_RESULT ok|degraded reasons=...`: `ok` only if every app's window came up in time (else `startup`), its
# connection was made, its window is visible and drawn (TextEdit's in paired as it was when both were ready, since the run closes
# it), every menu step of calculator gave the state it should (else `menu:<label>`), and every routine the server logged as
# unhandled is in apple_skylight_expected_unhandled below. It does not change the exit status.
#
# Backs up the prior launchservicesd and compositor once, and copies the new launchservicesd log lines to
# $logs/launchservicesd.log. Runs on the VM from ~/sugarplum-work/stage.
set -Eeuo pipefail
umask 077
# The routines the apps ask for that the server still answers as unhandled. Any other `unhandled routine=` makes
# APPLE_SKYLIGHT_RESULT degraded. Shorten it as routines get handled.
apple_skylight_expected_unhandled=(HWCaptureWindowListToIOSurface)
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
mode=${SUGARPLUM_HARNESS_MODE:-paired}
case $mode in
    # TextEdit's window is closed before the end, so it is judged by the list of when both were ready.
    paired) apps=(calculator textedit@both-ready) ;;
    calculator) apps=(calculator) ;;
    layout-de | textedit-windows) apps=(textedit) ;;
    *) echo "ERROR: no such mode: $mode (paired, calculator, layout-de or textedit-windows)" >&2; exit 2 ;;
esac
layer=apple-skylight
export DPREFIX=${DPREFIX:-$work/prefix-$layer}
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
aqua_prefix_ensure "$layer" "$DPREFIX"
# The helpers are installed by sugarplum-vm-apple-lsd.sh (just vm-test $mode runs it). Do not launch
# an app into a prefix that has no launchservicesd job: the app would wait for it forever.
for f in System/Library/LaunchDaemons/com.apple.coreservices.launchservicesd.plist System/Library/CoreServices/launchservicesd \
    usr/local/libexec/apple-launchservicesd.sh usr/lib/libsugarplum-layer-readback.dylib; do
    [[ -s $DPREFIX/$f ]] || { echo "ERROR: $DPREFIX/$f is missing: run this mode through sugarplum-vm-apple-lsd.sh (just vm-test $mode)" >&2; exit 1; }
done
aqua_prefix_skylight_expect "$DPREFIX" || exit 1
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
windows_up=0 # 1 once start_ready has seen the window of every app of the mode
failed_checks=0 # paired: the FAIL lines so far; the run exits nonzero if there is one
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
# One greppable line for an app of the mode (sugarplum-vm-apple-skylight.py): is its window in the server's window list, on
# screen, drawn?
apple_skylight_window_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" window "$1" "$logs" --app "$2"
}
# Informational: how many wakeups, event fetches and records the server had for an app (no verdict reads it).
apple_skylight_events_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" events "$1" "$logs" --app "$2"
}
# Informational: the frames the server published from an app's Mach window backings (no verdict reads it).
apple_skylight_backing_line() { # WSLOG APP
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" backing "$1" "$logs" --app "$2"
}
# Informational: how long the app took to draw after each press (no verdict reads it). Only in the modes with one app, because
# the log does not say which process a click went to.
apple_skylight_latency_line() {
    local pid
    ((${#apps[@]} == 1)) || return 0
    pid=$(python3 -I "$stage/sugarplum-vm-apple-skylight.py" pid "$1" "$logs" --app "${apps[0]}")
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
# The last line of the run: ok or degraded, and why. The menu steps of calculator are required if they were due: the window
# came up and the clicks are on.
apple_skylight_result_line() {
    local args=() name
    for name in "${apps[@]}"; do args+=(--app "$name"); done
    for name in "${apple_skylight_expected_unhandled[@]}"; do args+=(--expect-unhandled "$name"); done
    if [[ $windows_up != 1 ]]; then
        args+=(--startup-failed)
    elif [[ $mode == calculator && ${SUGARPLUM_HARNESS_CALCULATOR_CLICKS:-1} != 0 ]]; then
        args+=(--require-menus)
    fi
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" result "$1" "$logs" "${args[@]}"
}
# Remove the apps' saved window state, which AppKit restores at the next launch, from the prefix's home folder. Refuses a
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
    rm -rf -- "$saved/com.apple.calculator.savedState" "$saved/com.apple.TextEdit.savedState"
}
# The report on the apps, from the compositor's and the relay's logs and the apps' output (one directory for each start).
apple_skylight_report() {
    local report=$logs/apple-skylight-report.txt wslog=$logs/windowserver.log app name
    {
        echo "== connection"
        grep -E 'Mach (connection|application)' "$wslog" | head -5 || echo "(no Mach connection logged)"
        echo "== routines in first-use order: name id outcome count (answered=from state, stored=kept on the connection, provisional=stand-in, unhandled)"
        grep -oE 'mach routine=[A-Za-z0-9_?]+ id=[0-9]+ port=[A-Za-z]+ pid=[0-9]+ outcome=[a-z]+' "$wslog" | awk '
            { key=$2" "$3" "$4; if (!(key in n)) order[++k]=key; n[key]++ }
            END { for (i=1;i<=k;i++) printf "  %s x%d\n", order[i] "", n[order[i]] }
            ' | sed -E 's/routine=//; s/id=//; s/outcome=//' || true
        grep -oE 'unhandled routine=[A-Za-z0-9_]+ id=[0-9]+' "$wslog" | sort -u | sed 's/^/  (first call) /' || true
        echo "== how the apps ended: ${app_end:-unknown}"
        for app in "$logs"/*-[0-9]*/app.log; do
            [[ -f $app ]] || continue
            echo "-- ${app#"$logs"/}: crash trace (anchored on [crash_trace] signal= and its frames)"
            grep -E '^\[crash_trace\] (signal=|rip=|pc |#[0-9]+:)' "$app" | head -40 || true
            echo "-- ${app#"$logs"/}: tail"
            tail -n 40 "$app"
        done
        echo "== which SkyLight the apps loaded (dyld image lines; ours must be absent from the prefix)"
        grep -E 'dyld: loaded:.*(SkyLight|WatchdogClient)' "$logs"/*-[0-9]*/app.log 2>/dev/null || echo "(no SkyLight/WatchdogClient dyld line in an app.log)"
        local sky=$DPREFIX/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
        ls -l "$sky/SkyLight" "$sky/SkyLightStock" 2>&1 || true
        echo "== where an app was stuck at the deadline (gdb sample taken before the kill, thread 1 is the main thread; raw frames"
        echo "   on the VM, symbolize them on the Mac with harness/tools/symbolize-frames.py <this report or stack.log>)"
        for dir in "$logs"/*-[0-9]*/; do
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
        grep -E 'SLSCreateLayerContext|SLSSetWindowLayerContext|presenter|frame presented' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | head -8 || true
        grep -ohE 'frame presented wid=[0-9]+' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | sort | uniq -c | sed 's/^/   frames: /' || true
        grep -c 'frame presented' "$logs"/*-[0-9]*/layer-readback.log 2>/dev/null | sed 's/^/   total frame lines (per log): /' || true
        echo "   screenshots: $(ls "$logs"/apple-skylight-*.png 2>/dev/null | tr '\n' ' ')"
        for name in "${apps[@]}"; do apple_skylight_window_line "$wslog" "$name"; done
        echo "== window life in the server log (created / released / disconnected, in order)"
        grep -E 'window (created|released)|client disconnected|Mach connection' "$wslog" | tail -n 30 || true
        echo "== display system state: how often and how answered (full = the state, unchanged = empty)"
        grep -oE 'display system state pid=[0-9]+ cached_seed=[0-9]+ seed=[0-9]+ answer=[a-z]+' "$wslog" | sed -E 's/ pid=[0-9]+//' | sort | uniq -c || true
        echo "== every client of the relay, by pid (the server's own view; names are from the connection lines and the deadline process list)"
        local pids pid procs
        procs=$(ls "$logs"/*-[0-9]*/failed-processes.txt 2>/dev/null | head -1 || true)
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
        helper_section 'RunningBoard (the empty RunningBoard library only; no sugarplum-runningboardd job)' 'sugarplum-runningboardd' "$DPREFIX/var/log/apple-runningboardd.stderr"
        helper_section 'lsd (not started by this runner)' '/usr/libexec/lsd' "$DPREFIX/var/log/apple-db.stderr"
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
    if [[ ${kde_shortcuts_need_restore:-0} == 1 ]]; then restore_kde_shortcuts || rc=1; fi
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
    cp -f "$DPREFIX$relay_errlog" "$logs/relay-launchd.log" 2>/dev/null || true
    # The job's plist does not stay in the prefix: its socket is gone with this run.
    relay_remove "$DPREFIX"
    apple_skylight_report || true
    after=$(stat -c '%y' "$stock")
    printf 'Stock dyld mtime before=%s after=%s\n' "$prior" "$after" | tee -a "$logs/setup.log"
    [[ $prior == "$after" ]] || rc=1
    for name in calculator textedit; do
        for dir in "$logs/$name"-*/; do
            [[ -d $dir ]] || continue
            attempt_path=${dir%/}
            echo "ATTEMPT=${attempt_path##*-}" >> "$logs/$name.log"
            cat "$dir/app.log" >> "$logs/$name.log"
        done
    done
    if ((rc)); then
        tail -n 6 "$logs/setup.log" || true
    fi
    {
        for name in "${apps[@]}"; do
            apple_skylight_events_line "$logs/windowserver.log" "$name" || true
            apple_skylight_backing_line "$logs/windowserver.log" "$name" || true
        done
        apple_skylight_latency_line "$logs/windowserver.log" || true
        apple_skylight_result_line "$logs/windowserver.log" || true
    } | tee -a "$logs/apple-skylight-report.txt" || true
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
lsd=System/Library/CoreServices/launchservicesd
if [[ ! -d $backup ]]; then
    mkdir -p "$backup"
    cp -p "$DPREFIX/$lsd" "$backup/launchservicesd"
    if [[ -f $windowserver ]]; then
        cp -p "$windowserver" "$backup/sugarplum-windowserver"
    elif [[ $windowserver == "$work/bin/sugarplum-windowserver" && -f $work/bin/aqua-windowserver ]]; then
        cp -p "$work/bin/aqua-windowserver" "$backup/aqua-windowserver"
    fi
    echo "Backed up prior overlays to $backup"
fi
if [[ -f $artifacts/launchservicesd ]]; then install -m 0755 "$artifacts/launchservicesd" "$DPREFIX/$lsd"; fi
if [[ -f $artifacts/sugarplum-windowserver ]]; then install -m 0755 "$artifacts/sugarplum-windowserver" "$windowserver"; fi
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
darling_setup() {
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
apple_skylight_forget_windows
# The images of launchservicesd, from the same list: the relay tells it which app is in front.
relay_install "$DPREFIX" "$sock" "$logs/mach-relay.log" "$(paste -sd: "$probe/calculator-boundary-selection.txt")"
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
# The relay connects to the compositor as launchd loads its job, so Darling boots after the compositor.
darling_setup
relay_wait "$logs/mach-relay.log" || { echo "the relay did not start (see relay-launchd.log)"; exit 1; }
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck disable=SC2034 # read by launch() in sugarplum-vm-apps.sh
launch_readback=1
export SUGARPLUM_HARNESS_APP_LOG=${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}
private=/System/Library/PrivateFrameworks
apple_skylight=$private/SkyLight.framework/Versions/A/SkyLight:$private/WatchdogClient.framework/Versions/A/WatchdogClient
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# The host's Darling processes (pid, parent, state, command) at this moment: which helpers run and under which pid.
snapshot_processes() {
    ps -eo pid=,ppid=,stat=,args= | grep -E 'mldr|launchservicesd|runningboard|/lsd|sugarplum-mach-relay|darlingserver|launchd' | grep -v grep > "$1" || true
}
# The window list as the compositor holds it (OP_WINDOW_LIST, written next to the screenshots as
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
    line=$(apple_skylight_window_line "$logs/windowserver.log" calculator)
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
    snapshot_processes "$attempt_dir/$label-processes.txt"
    snapshot_windows_and_screen "$label"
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
    for ((attempt=1; attempt<=${SUGARPLUM_HARNESS_ATTEMPTS:-1}; attempt++)); do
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
start_calculator() {
    start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc:$apple_skylight" 'window flushed.*size=232x321'
}
# TextEdit first draws its document window at 586x476 and then makes it 601x491, its size on Big Sur.
start_textedit() {
    start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection:$apple_skylight" 'window flushed.*pos=\(118,54\).*601x491'
}
# Say how the apps are doing at the end of a mode ($app_end, for the report) and fail if one is gone.
check_apps() {
    local pid
    app_end=running
    for pid in "${app_pids[@]}"; do
        if ! kill -0 "$pid" 2>/dev/null; then
            wait "$pid" 2>/dev/null && app_end='exited 0' || app_end="exited rc=$?"
        fi
    done
    echo "Apps: $app_end"
    [[ $app_end == running ]]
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
# Check that the front window at level 0 is the expected app's. Polls fresh window lists ($logs/aw-<label>.json) for about 5 s.
# The list client allows a label at most 15 characters.
check_front() { # LABEL calculator|textedit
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
# Save the window list and a screenshot under the label, and check whether a menu of Calculator's is on screen.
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
# Click Calculator where TextEdit does not cover it: TextEdit at (118,54), 601x491, leaves only the top 3 points of
# Calculator at (171,51), 232x321, visible, so a click on its buttons would hit TextEdit.
raise_calculator() {
    mouse "$((calc_x+116)),$((calc_y+1))"
}
if [[ $mode == calculator ]]; then
    start_calculator
    windows_up=1
    # Click 2 + 3 = like the standalone control does (the window is 232x321 points at calculator_position; the centres are
    # the button grid: columns 87, 145, 203, rows 249 and 297, measured on review-fixes/native-events-20261221-215035.996LL6/
    # apple-skylight-deadline.png). A failing click does not fail the run.
    if [[ ${SUGARPLUM_HARNESS_CALCULATOR_CLICKS:-1} != 0 ]]; then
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
    check_apps
    if [[ ${SUGARPLUM_HARNESS_COMPOSITOR_EXIT:-0} == 1 ]]; then apple_skylight_compositor_exit; fi
    exit 0
fi
if [[ $mode == layout-de ]]; then
    start_textedit
    windows_up=1
    aqua_backend_maximize
    sleep 1
    mouse 500,185
    keys 16 -16 17 -17 18 -18 19 -19 20 -20 21 -21 57 -57 44 -44 42 3 -3 -42
    sleep .6
    aqua_snap "$sock" layout-de-typed
    snapshot_windows_and_screen deadline
    check_apps
    echo 'Completed layout-de typing sequence'
    exit 0
fi
if [[ $mode == textedit-windows ]]; then
    start_textedit
    windows_up=1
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
        snapshot_windows_and_screen tw-fail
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
    # The Fonts panel, ordered in and out with a group order (its level is set in the same transaction).
    if [[ $(aqua_backend) == winit ]]; then
        # KDE takes Meta+T for its tile editor before our window sees it, and leaves the editor open over the next run too.
        # cleanup() restores the shortcuts, also if the request reaches KDE but its reply times out.
        kde_shortcuts_need_restore=1
        block_kde_shortcuts true || step_fail 'KDE keeps its global shortcuts'
    fi
    keys 125 20 -20 -125
    wait_for 'Cmd+T shows the Fonts panel' 25 panel_appeared
    aqua_snap "$sock" tw-4-fonts-panel
    keys 125 20 -20 -125
    wait_for 'Cmd+T again takes the Fonts panel off screen' 25 panel_gone
    aqua_snap "$sock" tw-5-fonts-closed
    snapshot_windows_and_screen deadline
    check_apps
    echo 'PASS TextEdit is still running'
    echo 'Completed textedit-windows sequence'
    exit 0
fi
# --- paired
start_textedit
start_calculator
windows_up=1
aqua_backend_maximize
sleep 1
echo "Both windows ready, TextEdit pid=$text_pid wid=$text_wid"
relay_sides "$logs/windowserver.log" "$calc_pid" "$text_pid" || { echo 'FAIL sides: both apps must be on the Mach relay'; exit 1; }
check_front both-ready calculator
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
aqua_snap "$sock" calculator-raised || echo 'screenshot unavailable (calculator-raised)'
# In Calculator, over TextEdit's window: Escape, 4 + 5 =, then open the View menu and dismiss it with a click in
# TextEdit's text. That leaves TextEdit in front with nothing typed, so raise Calculator again for Caps Lock.
keys 1 -1 5 -5 42 13 -13 -42 6 -6 13 -13
sleep 3 # after 1 s the display could still be blank
aqua_snap "$sock" calculator-typed || echo 'screenshot unavailable (calculator-typed)'
mouse 245,12
sleep 1.5
check_menu pair-menu-open yes
mouse 600,400
sleep 1.5
check_menu pair-menu-gone no
mouse 500,185
check_front pair-text textedit
raise_calculator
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
mouse 717,543,799,611 # from the corner of the 601x491 window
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
sleep 3 # as for calculator-typed
aqua_snap "$sock" calculator-return
snapshot_windows_and_screen deadline
check_apps
if ((failed_checks)); then
    echo "paired: $failed_checks check(s) failed (see the FAIL lines)"
    exit 1
fi
echo 'Completed paired input, resize, close, and Calculator return sequence'
