#!/usr/bin/env bash
# Paired startup without the IOSurface limit override: TextEdit first, then Calculator.
# Samples iokitd, TextEdit and Calculator with gdb if Calculator has not presented after 20 s,
# then kills TextEdit and waits for Calculator. Runs on the VM from ~/sugarplum-work/stage.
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
logs=$(mktemp -d "$work/logs/iosurface-wait-$(date +%Y%m%d-%H%M%S).XXXXXX")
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
sample() {
    local tag=$1 name host_pid
    for name in iokitd TextEdit Calculator; do
        host_pid=$(ps -eo pid=,comm=,args= | awk -v name="$name" '$2 == "mldr" && index($3, "/" name) {print $1; exit}')
        [[ -n $host_pid ]] || { echo "SAMPLE $tag $name: no host pid"; continue; }
        echo "SAMPLE $tag $name host_pid=$host_pid"
        ps -p "$host_pid" -L -o pid,tid,stat,wchan:32,comm > "$logs/$tag-$name-threads.log"
        cat "/proc/$host_pid/maps" > "$logs/$tag-$name-maps.log"
        timeout -k 2 20 sudo -A gdb -q -nx -batch -x "$stage/sugarplum-vm-lock-sample.gdb" -p "$host_pid" > "$logs/$tag-$name-stack.log" 2>&1 || true
    done
}
echo "PHASE textedit $(date +%T.%N)"
start_ready textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
echo "PHASE calculator-launch $(date +%T.%N)"
for ((attempt=1; attempt<=5; attempt++)); do
    echo "ATTEMPT=$attempt" >> "$logs/calculator.log"
    launch calculator "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc"
    sleep 3
    kill -0 "${app_pids[-1]}" 2>/dev/null && break
    wait "${app_pids[-1]}" 2>/dev/null || true
    unset 'app_pids[-1]'
done
echo "PHASE calculator-alive attempt=$attempt $(date +%T.%N)"
calc_frame='window flushed.*pos=\(171,51\).*232x321'
if wait_pattern "$calc_frame" 80; then
    echo "RESULT calculator presented while TextEdit alive $(date +%T.%N)"
    sample presented
else
    echo "RESULT calculator not presented after 20s $(date +%T.%N)"
    sample stalled
    sleep 5
    sample stalled2
    echo "PHASE kill-textedit $(date +%T.%N)"
    kill -TERM "${app_pids[0]}" 2>/dev/null || true
    wait "${app_pids[0]}" 2>/dev/null || true
    app_pids=("${app_pids[@]:1}")
    if wait_pattern "$calc_frame" 120; then
        echo "RESULT calculator presented after TextEdit exit $(date +%T.%N)"
    else
        echo "RESULT calculator still not presented 30s after TextEdit exit $(date +%T.%N)"
        sample after-exit
    fi
fi
grep -nE 'client connected|client disconnected|window created|window flushed.*(586x476|232x321)' "$ws" | head -40
