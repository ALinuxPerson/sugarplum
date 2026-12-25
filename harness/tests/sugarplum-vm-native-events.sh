#!/usr/bin/env bash
# TextEdit and Calculator on Apple's own SkyLight against our compositor, in prefix-apple-skylight (the apple-skylight layer: no
# SkyLight of ours). The Mach relay job (sugarplum-vm-relay.sh) carries their messages, the readback library presents their
# pixels, and SkyLight, WatchdogClient and login are in their image lists. Run it through sugarplum-vm-apple-lsd.sh (just vm-test MODE),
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
#   layout-de  TextEdit alone with the de layout: types the keys q w e r t y space z shift+2 space. It fails unless TextEdit has
#     the German layout (the APPLE_SKYLIGHT_LAYOUT line) and shows the text qwertz y" (`PASS|FAIL text layout-de`), by the
#     pixels of layout-de-typed.png, which is the compositor's own screenshot on either backend. A wrong text does not stop the
#     run, but it then exits nonzero, also with SUGARPLUM_HARNESS_PIXEL_REPORT=1.
#   textedit-windows  TextEdit alone: Cmd+T shows the Fonts panel (level 3) and a second Cmd+T hides it, checked through the
#     compositor's window list (#99). Cmd+M, the save panel and the alert sheet are skipped (see the SKIP lines). It prints PASS
#     or FAIL per step and fails on the first FAIL. On winit it stops KDE from taking the shortcuts meanwhile.
# The other modes use the keyboard layout of SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT (default us). Before Darling starts, the
# runner writes the same layout to the prefix's HIToolbox preferences, where the apps get theirs from.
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
# published from its Mach window backings and whether any had a visible pixel. `APPLE_SKYLIGHT_LAYOUT app=... pid=...
# letters=... expected=...` says what the keys Q to P type in the keyboard layout the first app has. In the modes with one app,
# `APPLE_SKYLIGHT_LATENCY pid=P presses=N answered=N median_ms=N max_ms=N slow=N no_frame=N` (informational, from
# sugarplum-vm-input-latency.py) says how long the app took to draw after each key and left button press. The very last line is
# `APPLE_SKYLIGHT_RESULT ok|degraded reasons=...`: `ok` only if every app's window came up in time (else `startup`), its
# connection was made, its window is visible and drawn (TextEdit's in paired as it was when both were ready, since the run closes
# it), every menu step of calculator gave the state it should (else `menu:<label>`), the first app has the layout de or us if
# that was chosen (else `layout:<letters>`), and every routine the server logged as unhandled is in
# apple_skylight_expected_unhandled below. It does not change the exit status, but a wrong layout fails layout-de.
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
    usr/local/libexec/apple-launchservicesd.sh usr/lib/libsugarplum-{layer-readback,preference-access}.dylib; do
    [[ -s $DPREFIX/$f ]] || { echo "ERROR: $DPREFIX/$f is missing: run this mode through sugarplum-vm-apple-lsd.sh (just vm-test $mode)" >&2; exit 1; }
done
aqua_prefix_skylight_expect "$DPREFIX" || exit 1
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$stage/sugarplum-vm-apple-skylight.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"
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
failed_checks=0 # paired and layout-de: the FAIL lines so far; the run exits nonzero if there is one
keyboard_layout=${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-us}
if [[ $mode == layout-de ]]; then keyboard_layout=de; fi
apple_skylight_expected_letters=$(apple_skylight_layout_letters "$keyboard_layout")
lsd_candidates=("$DPREFIX/private/var/log/sugarplum-launchservicesd.log" "$DPREFIX/var/log/sugarplum-launchservicesd.log" "$DPREFIX/private/tmp/sugarplum-launchservicesd.log")
declare -A lsd_base=()
for f in "${lsd_candidates[@]}"; do
    if [[ -f $f ]]; then lsd_base[$f]=$(wc -l < "$f"); else lsd_base[$f]=0; fi
done
stock=/usr/local/libexec/darling/usr/lib/dyld
prior=$(stat -c '%y' "$stock")
ws=$logs/wayland.log
# Whether a menu of Calculator's is on screen in the window list saved under this label.
apple_skylight_menu_line() {
    python3 -I "$stage/sugarplum-vm-apple-skylight.py" menu "$1" "$logs" --label "$2"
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
    apple_skylight_verdict "$logs/windowserver.log"
    # The other modes are only degraded by a wrong layout, but it is what this one is for.
    if [[ $mode == layout-de ]] && ! apple_skylight_layout_line "$logs/windowserver.log" > /dev/null; then
        [[ $rc != 0 ]] || rc=1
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
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
darling_setup() {
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
apple_skylight_forget_windows com.apple.calculator com.apple.TextEdit
apple_skylight_keyboard_layout "$keyboard_layout"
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
aqua_check_binaries "$ws_pid" "$DPREFIX"
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck disable=SC2034 # read by launch() in sugarplum-vm-apps.sh
launch_readback=1
export SUGARPLUM_HARNESS_APP_LOG=${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# shellcheck source=harness/tests/sugarplum-vm-pixels.sh
source "$stage/sugarplum-vm-pixels.sh"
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
# layout-de: check that TextEdit shows qwertz y" by the pixels of that text. The references are for 1x and 2x.
layout_de_text=(af1df8acca69785ae83a136b97ecb7a305121f6abbdb49615f33ec05c59a323a
    08338dbabc4f2474b1b51ebdc10ec47d2aa669efca25033fb2ab1c359952ff2b)
check_layout_text() {
    # Report mode would take a wrong text for a right one.
    if aqua_desktop_snap "$sock" layout-de-typed \
        && SUGARPLUM_HARNESS_PIXEL_REPORT='' check_region layout-de-typed 51x16+122+141 "${layout_de_text[@]}"; then
        echo 'PASS text layout-de'
    else
        echo 'FAIL text layout-de'
        failed_checks=$((failed_checks + 1))
    fi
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
    # The space at the end moves the blinking caret out of the checked region.
    keys 16 -16 17 -17 18 -18 19 -19 20 -20 21 -21 57 -57 44 -44 42 3 -3 -42 57 -57
    sleep 2 # the first key's frame has taken up to 0.9 s
    check_layout_text
    snapshot_windows_and_screen deadline
    check_apps
    if ((failed_checks)); then
        echo 'layout-de: the typed text is wrong or could not be checked (see the FAIL line and layout-de-typed.png)'
        exit 1
    fi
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
