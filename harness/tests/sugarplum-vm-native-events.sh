#!/usr/bin/env bash
# Paired TextEdit and Calculator workflow (typing, resize, close, Calculator return) with the
# native SkyLight event path, the stage/native-events overlays,
# and a keyboard layout announced by the compositor (SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT, default us).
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
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
export DPREFIX=${DPREFIX:-$work/prefix-calculator-vm}
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
aqua_prefix_ensure base "$DPREFIX"
artifacts=${SUGARPLUM_HARNESS_NATIVE_EVENTS_ARTIFACTS:-$stage/native-events}
windowserver=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
logs=$(mktemp -d "$work/logs/native-events-$(date +%Y%m%d-%H%M%S).XXXXXX")
mode=${SUGARPLUM_HARNESS_MODE:-paired}
run=$(mktemp -d /tmp/aqua-paired-vm.XXXXXX)
sock=$run/windowserver.sock
echo "LOGS=$logs"
export SUDO_ASKPASS=$stage/vm-askpass.sh
# shellcheck source=harness/sugarplum-vm-backend.sh
source "$stage/sugarplum-vm-backend.sh"
ws_pid=
app_pids=()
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
if [[ -f $artifacts/SkyLight ]]; then install -m 0755 "$artifacts/SkyLight" "$DPREFIX/$sky"; fi
if [[ -f $artifacts/launchservicesd ]]; then install -m 0755 "$artifacts/launchservicesd" "$DPREFIX/$lsd"; fi
if [[ -f $artifacts/sugarplum-windowserver ]]; then install -m 0755 "$artifacts/sugarplum-windowserver" "$windowserver"; fi
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
{
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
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
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
capture_startup() {
    local label=$1 host_pid
    tail -n "+$first_line" "$ws" > "$attempt_dir/$label-wayland.log"
    grep -E 'window (created|shaped|flushed|moved|ordered|released) ' "$attempt_dir/$label-wayland.log" > "$attempt_dir/$label-windows.log" || true
    [[ $label != ready ]] || return 0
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
    for ((attempt=1; attempt<=${SUGARPLUM_HARNESS_ATTEMPTS:-5}; attempt++)); do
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
start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*size=232x321'
aqua_backend_maximize
sleep 1
echo "Both windows ready, TextEdit pid=$text_pid wid=$text_wid"
calc_pos=$(calculator_position)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 2 -2 42 13 -13 -42 2 -2 13 -13
# Hold right Shift in Calculator, switch apps, then type and release in TextEdit.
aqua_input 18 keys --pointer-log "$ws" 54 500,185 30 -30 16 -16 22 -22 30 -30 -54
sleep .6
aqua_snap "$sock" held-shift
keys 14 -14 14 -14 14 -14 14 -14
mouse "$((calc_x+179)),$((calc_y+45))"
# Enable Caps Lock in Calculator, then type in TextEdit without toggling it there.
keys 58 -58
mouse 500,185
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
sleep .6
aqua_snap "$sock" calculator-return
for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
echo 'Completed paired input, resize, close, and Calculator return sequence'
