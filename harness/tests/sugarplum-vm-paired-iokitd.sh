#!/usr/bin/env bash
# Full paired TextEdit and Calculator workflow (typing, resize, close, Calculator return)
# with the patched iokitd and no IOSurface limit override. Runs on the VM from ~/sugarplum-work/stage.
set -Eeuo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
export DPREFIX=$work/prefix-calculator-vm
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "${stage:-$work/stage}/sugarplum-vm-prefix.sh"
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"
aqua_prefix_ensure base "$DPREFIX"
export XDG_RUNTIME_DIR=/run/user/$(id -u) WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
logs=$(mktemp -d "$work/logs/paired-iokitd-$(date +%Y%m%d-%H%M%S).XXXXXX")
run=$(mktemp -d /tmp/aqua-paired-vm.XXXXXX)
sock=$run/windowserver.sock
echo "LOGS=$logs"
ws_pid=
app_pids=()
stock=/usr/local/libexec/darling/usr/lib/dyld
prior=$(stat -c '%y' "$stock")
ws=$logs/wayland.log
cleanup() {
    local rc=$?
    trap - EXIT
    for pid in "${app_pids[@]}" "$ws_pid"; do
        if [[ -n $pid ]]; then
            kill -TERM "$pid" 2>/dev/null || true
            wait "$pid" 2>/dev/null || true
        fi
    done
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1 || true
    rm -f "$sock"
    rmdir "$run"
    if [[ -f $ws ]]; then
        while read -r owner wid; do
            backing=/tmp/sugarplum/surfaces/$owner-$wid.shm
            if [[ -f $backing && -O $backing ]]; then rm -- "$backing"; fi
        done < <(sed -nE 's/.*window (created|flushed) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$ws" | sort -u)
    fi
    {
        after=$(stat -c '%y' "$stock")
        printf 'Stock dyld mtime before=%s after=%s\n' "$prior" "$after"
    } | tee -a "$logs/setup.log"
    if ((rc)); then
        tail -n 6 "$logs/textedit.log" "$logs/calculator.log" "$logs/setup.log" || true
    fi
    exit "$rc"
}
trap cleanup EXIT
exec > >(tee "$logs/harness.log") 2>&1
export SUDO_ASKPASS=$stage/vm-askpass.sh
sudo -A -v
timeout -k 2 10 darling shutdown </dev/null > "$logs/setup.log" 2>&1 || true
install -m 0755 "$stage/libaqua-app-metadata-test.dylib" "$DPREFIX/usr/lib/libaqua-app-metadata-test.dylib"
install -m 0755 "$stage/iokitd-patched" "$DPREFIX/usr/sbin/iokitd"
{
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$logs/setup.log" 2>&1
SUGARPLUM_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug "$work/bin/sugarplum-windowserver" --socket "$sock" --width 1280 --height 800 > "$ws" 2>&1 &
ws_pid=$!
for ((i=0; i<50; i++)); do
    grep -q 'Smithay nested Wayland compositor started' "$ws" && break
    kill -0 "$ws_pid"
    sleep .2
done
test -S "$sock"
aqua_check_binaries "$ws_pid" "$DPREFIX"
core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:$(paste -sd: "$probe/calculator-boundary-selection.txt")
calc=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
launch() {
    local name=$1 executable=$2 images=$3
    echo "START $name"
    timeout -k 3 150 darling shell /usr/bin/env \
        STUB_VERBOSE=1 SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug DYLD_PRINT_LIBRARIES=1 "${os_log_env[@]}" \
        "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib \
        "/Volumes/SystemRoot$executable" -NSWindowHostsLayersInWindowServer NO </dev/null >> "$logs/$name.log" 2>&1 &
    app_pids+=("$!")
}
start_ready() {
    local name=$1 executable=$2 images=$3 frame=$4 pid
    for ((attempt=1; attempt<=5; attempt++)); do
        printf 'ATTEMPT=%s\n' "$attempt" >> "$logs/$name.log"
        launch "$name" "$executable" "$images"
        if wait_pattern "$frame" 48; then
            return 0
        fi
        pid=${app_pids[-1]}
        kill -TERM "$pid" 2>/dev/null || true
        wait "$pid" 2>/dev/null || true
        unset 'app_pids[-1]'
    done
    return 1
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
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
snap() {
    timeout -k 2 10 spectacle -a -b -n -o "$logs/$1.png"
}
mouse() {
    aqua_input 18 mouse "$ws" "$@"
}
keys() {
    aqua_input 10 keys "$@"
}
start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
start_ready calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*pos=\(171,51\).*232x321'
gdbus call --session --dest org.kde.kglobalaccel --object-path /component/kwin --method org.kde.kglobalaccel.Component.invokeShortcut 'Window Maximize'
sleep 1
text_owner=$(sed -nE 's/.*window flushed pid=([0-9]+) wid=([0-9]+) pos=\(118,54\) size=586x476.*/\1 \2/p' "$ws" | head -1)
read -r text_pid text_wid <<< "$text_owner"
echo "Both windows ready, TextEdit pid=$text_pid wid=$text_wid"
mouse 350,96
keys 2 -2 42 13 -13 -42 2 -2 13 -13
mouse 500,185
keys 30 -30 16 -16 22 -22 30 -30 57 -57 20 -20 18 -18 45 -45 20 -20
sleep .6
snap typed
mouse 702,528,784,596
wait_pattern "window flushed pid=$text_pid wid=$text_wid .*size=6[3-9][0-9]x5[0-9][0-9]" 36
sleep .6
snap resized
keys 125 44 -44 -125
mouse 132,68
wait_pattern "window released pid=$text_pid wid=$text_wid" 36
snap closed
calc_pos=$(sed -nE 's/.*window flushed.* pos=\(([0-9]+),([0-9]+)\) size=232x321.*/\1 \2/p' "$ws" | tail -1)
read -r calc_x calc_y <<< "$calc_pos"
mouse "$((calc_x+179)),$((calc_y+45))"
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep .6
snap calculator-return
for pid in "${app_pids[@]}"; do kill -0 "$pid"; done
echo 'Completed paired input, resize, close, and Calculator return sequence'
