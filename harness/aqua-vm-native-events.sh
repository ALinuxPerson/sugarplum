#!/usr/bin/env bash
# Paired TextEdit and Calculator workflow (typing, resize, close, Calculator return) with the
# native SkyLight event path (A4D_SKYLIGHT_EVENT_PATH, default native), the stage/native-events overlays,
# and a keyboard layout announced by the compositor (A4D_WINDOWSERVER_KEYBOARD_LAYOUT, default us).
# A4D_HARNESS_MODE=layout-de runs TextEdit only with the de layout and types q w e r t y space z shift+2.
# A4D_HARNESS_MODE=calculator runs the standalone Calculator control.
# Backs up the prior SkyLight/launchservicesd/compositor once, and copies the new launchservicesd
# log lines to $logs/launchservicesd.log. Runs on the VM from ~/aqua4darling-work/stage.
set -Eeuo pipefail
umask 077
work=$HOME/aqua4darling-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
export DPREFIX=${DPREFIX:-$work/prefix-calculator-vm}
artifacts=${A4D_HARNESS_NATIVE_EVENTS_ARTIFACTS:-$stage/native-events}
windowserver=${A4D_HARNESS_WINDOWSERVER_BIN:-$work/bin/a4d-windowserver}
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
logs=$(mktemp -d "$work/logs/native-events-$(date +%Y%m%d-%H%M%S).XXXXXX")
mode=${A4D_HARNESS_MODE:-paired}
run=$(mktemp -d /tmp/aqua-paired-vm.XXXXXX)
sock=$run/windowserver.sock
echo "LOGS=$logs"
export SUDO_ASKPASS=$stage/vm-askpass.sh
# shellcheck source=harness/aqua-vm-backend.sh
source "$stage/aqua-vm-backend.sh"
ws_pid=
app_pids=()
event_path=${A4D_SKYLIGHT_EVENT_PATH:-native}
keyboard_layout=${A4D_WINDOWSERVER_KEYBOARD_LAYOUT:-us}
if [[ $mode == layout-de ]]; then keyboard_layout=de; fi
lsd_candidates=("$DPREFIX/private/var/log/aqua4darling-launchservicesd.log" "$DPREFIX/var/log/aqua4darling-launchservicesd.log" "$DPREFIX/private/tmp/aqua4darling-launchservicesd.log")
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
            backing=/tmp/aqua-win-$owner-$wid.shm
            if [[ -f $backing && -O $backing ]]; then rm -- "$backing"; fi
        done < <(sed -nE 's/.*OP_(CREATE|FLUSH) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$ws" | sort -u)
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
echo "A4D_HARNESS_MODE=$mode A4D_SKYLIGHT_EVENT_PATH=$event_path A4D_WINDOWSERVER_KEYBOARD_LAYOUT=$keyboard_layout A4D_HARNESS_BACKEND=$(aqua_backend)"
backup=${A4D_HARNESS_NATIVE_EVENTS_BACKUP:-$work/backup-pre-native-events}
sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight
lsd=System/Library/CoreServices/launchservicesd
if [[ ! -d $backup ]]; then
    mkdir -p "$backup"
    cp -p "$DPREFIX/$sky" "$backup/SkyLight"
    cp -p "$DPREFIX/$lsd" "$backup/launchservicesd"
    if [[ -f $windowserver ]]; then
        cp -p "$windowserver" "$backup/a4d-windowserver"
    elif [[ $windowserver == "$work/bin/a4d-windowserver" && -f $work/bin/aqua-windowserver ]]; then
        cp -p "$work/bin/aqua-windowserver" "$backup/aqua-windowserver"
    fi
    echo "Backed up prior overlays to $backup"
fi
if [[ -f $artifacts/SkyLight ]]; then install -m 0755 "$artifacts/SkyLight" "$DPREFIX/$sky"; fi
if [[ -f $artifacts/launchservicesd ]]; then install -m 0755 "$artifacts/launchservicesd" "$DPREFIX/$lsd"; fi
if [[ -f $artifacts/a4d-windowserver ]]; then install -m 0755 "$artifacts/a4d-windowserver" "$windowserver"; fi
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
{
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
aqua_backend_enter "$logs/compositor.pid"
A4D_WINDOWSERVER_KEYBOARD_LAYOUT="$keyboard_layout" A4D_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" RUST_LOG=info,a4d_windowserver=debug aqua_backend_exec "$windowserver" --socket "$sock" --width 1280 --height 800 > "$ws" 2>&1 &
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
core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:$(paste -sd: "$probe/calculator-boundary-selection.txt")
calc=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
launch() {
    local name=$1 executable=$2 images=$3
    echo "START $name"
    timeout -k 3 300 darling shell /usr/bin/env \
        STUB_VERBOSE=1 A4D_SKYLIGHT_STUB_VERBOSE=1 A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 DYLD_PRINT_LIBRARIES=1 "A4D_SKYLIGHT_EVENT_PATH=$event_path" \
        "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
        "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$attempt_dir/skylight.log" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib \
        "/Volumes/SystemRoot$executable" -NSWindowHostsLayersInWindowServer NO </dev/null > "$attempt_dir/app.log" 2>&1 &
    app_pids+=("$!")
}
# shellcheck source=harness/aqua-vm-readiness.sh
source "$stage/aqua-vm-readiness.sh"
# shellcheck source=harness/aqua-vm-input.sh
source "$stage/aqua-vm-input.sh"
capture_startup() {
    local label=$1 host_pid
    tail -n "+$first_line" "$ws" > "$attempt_dir/$label-wayland.log"
    grep -E 'OP_(CREATE|SHAPE|FLUSH|MOVE|ORDER|RELEASE) ' "$attempt_dir/$label-wayland.log" > "$attempt_dir/$label-windows.log" || true
    [[ $label != ready ]] || return 0
    aqua_snap "$sock" "$name-$attempt/$label" || echo "Screenshot unavailable for $name $label"
    [[ $label == failed ]] || return 0
    host_pid=$(ps -eo pid=,comm=,args= | awk -v exe="/Volumes/SystemRoot$executable" '$2=="mldr" && $3==exe {pid=$1} END {print pid}')
    if [[ -n $host_pid ]]; then
        ps -L -p "$host_pid" -o pid,tid,stat,wchan:32 > "$attempt_dir/threads.log" || true
        timeout -k 2 16 sudo -A gdb -q -nx -batch -x "$stage/aqua-vm-lock-sample.gdb" -p "$host_pid" > "$attempt_dir/stack.log" 2>&1 || true
    fi
}
start_ready() {
    local name=$1 executable=$2 images=$3 frame=$4 pid attempt first_line attempt_dir app_name owner started elapsed slow deadline next_sample
    app_name=${executable##*/}
    for ((attempt=1; attempt<=${A4D_HARNESS_ATTEMPTS:-5}; attempt++)); do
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
    sed -nE "s/.*OP_FLUSH pid=$calc_pid wid=$calc_wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$ws" | tail -1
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
    start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'OP_FLUSH.*size=232x321'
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
    start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'OP_FLUSH.*pos=\(118,54\).*586x476'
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
start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'OP_FLUSH.*pos=\(118,54\).*586x476'
start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'OP_FLUSH.*size=232x321'
aqua_backend_maximize
sleep 1
echo "Both windows ready, TextEdit pid=$text_pid wid=$text_wid"
calc_pos=$(calculator_position)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 2 -2 42 13 -13 -42 2 -2 13 -13
mouse 500,185
keys 30 -30 16 -16 22 -22 30 -30 57 -57 20 -20 18 -18 45 -45 20 -20
sleep .6
aqua_snap "$sock" typed
mouse 702,528,784,596
wait_pattern "OP_FLUSH pid=$text_pid wid=$text_wid .*size=6[3-9][0-9]x5[0-9][0-9]" 36
sleep .6
aqua_snap "$sock" resized
keys 125 44 -44 -125
mouse 132,68
wait_pattern "OP_RELEASE pid=$text_pid wid=$text_wid" 36
aqua_snap "$sock" closed
calc_pos=$(calculator_position)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep .6
aqua_snap "$sock" calculator-return
for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
echo 'Completed paired input, resize, close, and Calculator return sequence'
