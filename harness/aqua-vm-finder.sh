#!/usr/bin/env bash
# Bounded Finder startup diagnostic on a dedicated copy of the idle VM prefix.
set -euo pipefail
umask 077
work=$HOME/aqua4darling-work
stage=$work/stage
export DPREFIX=$work/prefix-finder-diag
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
exe=/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
echo "5d7d0db44dbe733892220377c67e7417ba4b918abde4d347433a0f24badd1e82  $DPREFIX$exe" | sha256sum -c -
keyfile=$work/secrets/dsmos-key
if [[ ! -f $keyfile || $(wc -c < "$keyfile") -ne 64 ]]; then
    echo "$keyfile is missing or not 64 bytes; run harness/vm-stage-dsmos-key.sh on the Mac" >&2
    exit 1
fi
dsmos_key=$(< "$keyfile")
logs=$(mktemp -d "$work/logs/finder-$(date +%Y%m%d-%H%M%S).XXXXXX")
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1
sock=$logs/ws.sock
stock=/usr/local/libexec/darling/usr/lib/dyld
prior=$(stat -c %y "$stock")
# shellcheck disable=SC2329 # Invoked by the EXIT trap.
cleanup() {
    rc=$?
    set +e
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1
    if [[ -n ${ws:-} ]]; then
        kill "$ws"
        wait "$ws"
        while read -r owner wid; do
            file=/tmp/aqua-win-$owner-$wid.shm
            if [[ -f $file && -O $file ]]; then rm -- "$file"; fi
        done < <(sed -nE 's/.*OP_(CREATE|FLUSH) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$logs/wayland.log" | sort -u)
    fi
    if [[ -f $lsd ]]; then tail -n "+$((lines + 1))" "$lsd" > "$logs/launchservicesd.log"; fi
    rm -f "$sock"
    after=$(stat -c %y "$stock")
    echo "Stock dyld mtime before=$prior after=$after"
    [[ $prior == "$after" ]] || rc=1
    exit "$rc"
}
lsd=$DPREFIX/private/var/log/aqua4darling-launchservicesd.log
lines=0
if [[ -f $lsd ]]; then lines=$(wc -l < "$lsd"); fi
trap cleanup EXIT
folder=/Users/$(id -un)/FinderTest
mkdir -p "$DPREFIX$folder/Subfolder"
touch "$DPREFIX$folder"/{Alpha,Bravo}.txt
timeout -k 3 25 darling shell uname -a </dev/null > "$logs/setup.log" 2>&1
if [[ ${CHECK_FREADLINK:-0} == 1 ]]; then
    timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/freadlink-probe" </dev/null
fi
AQUA_LOG_FILE="$logs/windowserver.log" RUST_LOG=info,a4d_windowserver=debug \
    "$work/bin/a4d-windowserver" --socket "$sock" --width 1280 --height 800 > "$logs/wayland.log" 2>&1 &
ws=$!
for ((i=0; i<60; i++)); do
    grep -q 'Smithay nested Wayland compositor started' "$logs/wayland.log" && break
    sleep .2
done
test -S "$sock"
grep -q 'Smithay nested Wayland compositor started' "$logs/wayland.log"
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")
if [[ -s $stage/finder-images.txt ]]; then
    cp "$stage/finder-images.txt" "$logs/"
    images+=:$(paste -sd: "$logs/finder-images.txt")
fi
tracer=/usr/lib/libdarling_crash_trace.dylib
if [[ ${CHECK_FINDER_PAGE:-0} == 1 ]]; then
    test -f "$stage/libfinder-page-trace.dylib"
    tracer=/Volumes/SystemRoot$stage/libfinder-page-trace.dylib
fi
timeout -k 3 45 darling shell /usr/bin/env STUB_VERBOSE=1 AQUA_SEND_OPEN_APPLICATION=1 \
    DYLD_PRINT_LIBRARIES=1 AQUA_EVENT_PATH=native "AQUA_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
    "AQUA_LOG_FILE=/Volumes/SystemRoot$logs/skylight.log" DYLD_SHARED_REGION=private \
    "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES="$tracer":/usr/lib/libaqua-app-metadata-test.dylib \
    "A4D_DSMOS_KEY=$dsmos_key" \
    "$exe" -NSWindowHostsLayersInWindowServer NO "$folder" </dev/null > "$logs/app.log" 2>&1 &
app=$!
for ((i=0; i<80; i++)); do
    kill -0 "$app" 2>/dev/null || break
    sleep .25
done
if kill -0 "$app" 2>/dev/null; then
    timeout -k 2 8 spectacle -a -b -n -o "$logs/finder.png" || true
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
    if [[ $pid =~ ^[0-9]+$ ]]; then
        SUDO_ASKPASS=$stage/vm-askpass.sh timeout -k 2 12 sudo -A gdb -nx -batch -ex 'thread apply all bt' -p "$pid" > "$logs/stack.log" 2>&1 || true
    fi
fi
rc=0
wait "$app" || rc=$?
echo "Finder status=$rc"
tail -15 "$logs/app.log" | cut -c1-240
exit "$rc"
