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
    if [[ -n ${binding_trace:-} ]]; then
        kill -INT "$binding_trace" 2>/dev/null
        wait "$binding_trace"
    fi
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
lsd=$DPREFIX/var/log/aqua4darling-launchservicesd.log
if [[ ! -f $lsd && -f $DPREFIX/private/var/log/aqua4darling-launchservicesd.log ]]; then
    lsd=$DPREFIX/private/var/log/aqua4darling-launchservicesd.log
fi
lines=0
if [[ -f $lsd ]]; then lines=$(wc -l < "$lsd"); fi
trap cleanup EXIT
sample_host() {
    local sample state
    local states=(nominal fair serious critical)
    if [[ ${AQUA_THERMAL_STREAM:-0} == 1 ]]; then
        while IFS= read -r -t 0.01 -u 3 sample; do
            case $sample in
                [0-3]) state=${states[sample]} ;;
                *) state=unknown ;;
            esac
            echo "elapsed_s=$SECONDS host_thermal=$state"
        done
    fi
}
sample_host
folder=/Users/$(id -un)/FinderTest
GOTO_PATH=${GOTO_PATH:-$folder}
if [[ $GOTO_PATH != /* || ! $GOTO_PATH =~ ^[A-Za-z0-9/._\ -]+$ ]]; then
    echo "Invalid GOTO_PATH '$GOTO_PATH': must start with / and use only [A-Za-z0-9/._ -]" >&2
    exit 2
fi
echo "goto_path=$GOTO_PATH"
mkdir -p "$DPREFIX$folder/Subfolder"
touch "$DPREFIX$folder"/{Alpha,Bravo}.txt
timeout -k 3 25 darling shell uname -a </dev/null > "$logs/setup.log" 2>&1
# Darling resets the system version on boot. Restore the same identity as the controls.
version=/System/Library/CoreServices/SystemVersion.plist
probe=$stage/dist/experiments/big-sur-cache
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null >> "$logs/setup.log" 2>&1
timeout -k 2 10 darling shell sw_vers </dev/null >> "$logs/setup.log" 2>&1
grep -Eq '^ProductVersion:[[:space:]]+11\.7\.11$' "$logs/setup.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/setup.log"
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
# The optional input sequence is specific to the configured VM's US keyboard.
keys() {
    kill -0 "$app" 2>/dev/null || return 1
    timeout -k 2 12 sudo -A /usr/bin/python3 "$stage/aqua-input.py" "$@"
}
wait_for_event() {
    local pattern=$1 n
    for ((n=0; n<24; n++)); do
        sample_host
        kill -0 "$app" 2>/dev/null || return 1
        grep -Eq "$pattern" "$logs/wayland.log" && return 0
        sleep .2
    done
    echo "Missing Finder event: $pattern"
    return 1
}
# Print evdev keycodes (press positive, release negative) for a US layout.
path_keys() {
    local str=$1 i c code
    local -A map=([a]=30 [b]=48 [c]=46 [d]=32 [e]=18 [f]=33 [g]=34 [h]=35 [i]=23 [j]=36
        [k]=37 [l]=38 [m]=50 [n]=49 [o]=24 [p]=25 [q]=16 [r]=19 [s]=31 [t]=20 [u]=22
        [v]=47 [w]=17 [x]=45 [y]=21 [z]=44 [1]=2 [2]=3 [3]=4 [4]=5 [5]=6 [6]=7 [7]=8
        [8]=9 [9]=10 [0]=11 ['/']=53 ['.']=52 ['-']=12 [' ']=57)
    for ((i=0; i<${#str}; i++)); do
        c=${str:i:1}
        if [[ $c == _ ]]; then
            echo "42 12 -12 -42"
        elif [[ $c == [A-Z] ]]; then
            code=${map[${c,,}]}
            echo "42 $code -$code -42"
        else
            code=${map[$c]}
            echo "$code -$code"
        fi
    done
}
start_binding_trace() {
    local pid n
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
    if [[ ! $pid =~ ^[0-9]+$ ]]; then
        echo 'Finder binding trace needs exactly one Finder host PID' >&2
        return 1
    fi
    timeout -s INT -k 2 20 sudo -A gdb -q -nx -batch \
        -iex 'set debuginfod enabled off' -iex 'set auto-load off' -p "$pid" \
        -x "$stage/aqua-vm-finder-binding.gdb" </dev/null > "$logs/binding-trace.log" 2>&1 &
    binding_trace=$!
    for ((n=0; n<40; n++)); do
        sample_host
        if ! kill -0 "$app" 2>/dev/null || ! kill -0 "$binding_trace" 2>/dev/null; then
            break
        fi
        if grep -q '^FINDER_BINDING_TRACE_READY ' "$logs/binding-trace.log"; then
            echo "Finder binding trace ready for Return (host PID $pid)"
            return 0
        fi
        sleep .2
    done
    echo "Finder binding trace did not attach; see $logs/binding-trace.log" >&2
    return 1
}
open_test_folder() {
    local point x y alert=$1
    export SUDO_ASKPASS=$stage/vm-askpass.sh
    gdbus call --session --dest org.kde.kglobalaccel --object-path /component/kwin --method org.kde.kglobalaccel.Component.invokeShortcut 'Window Maximize'
    sleep 1
    point=$(sed -nE 's/.*pointer at ([0-9]+),([0-9]+).*/\1 \2/p' "$logs/wayland.log" | tail -1)
    read -r x y <<< "${point:-0 372}"
    # Click OK in the iCloud Drive warning, then Command-Shift-G.
    kill -0 "$app" 2>/dev/null || return 0
    timeout -k 2 18 sudo -A /usr/bin/python3 "$stage/aqua-vm-paired-mouse.py" "$logs/wayland.log" "$x" "$y" 640,398
    wait_for_event "OP_RELEASE .*wid=$alert$" || return 0
    sleep 1
    timeout -k 2 8 spectacle -a -b -n -o "$logs/after-alert.png" || true
    keys 125 42 34 -34 -42 -125
    wait_for_event 'OP_TITLE .*title="Go to Folder"' || return 0
    sleep 1
    # Select the previous entry and type $GOTO_PATH.
    # shellcheck disable=SC2046 # path_keys output is word-split on purpose.
    keys 125 30 -30 -125 $(path_keys "$GOTO_PATH")
    sample_host
    timeout -k 2 8 spectacle -a -b -n -o "$logs/go-to-folder.png" || true
    if [[ ${FINDER_BINDING_TRACE:-0} == 1 ]]; then
        start_binding_trace
    fi
    keys 28 -28
    sleep 3
    if kill -0 "$app" 2>/dev/null; then
        timeout -k 2 8 spectacle -a -b -n -o "$logs/after-return.png" || true
    fi
}
desktop_seen=0
for ((i=0; i<80; i++)); do
    sample_host
    kill -0 "$app" 2>/dev/null || break
    if (( !desktop_seen )) && grep -q 'OP_FLUSH .*size=1280x800 ' "$logs/wayland.log"; then
        desktop_seen=1
        timeout -k 2 8 spectacle -a -b -n -o "$logs/desktop.png" || true
    fi
    if [[ ${FINDER_INPUT:-0} == 1 && $folder == /Users/alp/FinderTest ]]; then
        alert=$(sed -nE 's/.*OP_FLUSH .*wid=([0-9]+) pos=\(510,148\) size=260x284 .*seq=3$/\1/p' "$logs/wayland.log" | tail -1)
        if [[ -n $alert ]]; then
            open_test_folder "$alert"
            break
        fi
    fi
    sleep .25
done
if kill -0 "$app" 2>/dev/null; then
    timeout -k 2 8 spectacle -a -b -n -o "$logs/finder.png" || true
    if [[ -z ${binding_trace:-} ]] || ! kill -0 "$binding_trace" 2>/dev/null; then
        pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
        if [[ $pid =~ ^[0-9]+$ ]]; then
            SUDO_ASKPASS=$stage/vm-askpass.sh timeout -k 2 12 sudo -A gdb -nx -batch -ex 'thread apply all bt' -p "$pid" > "$logs/stack.log" 2>&1 || true
        fi
    fi
fi
rc=0
wait "$app" || rc=$?
sample_host
echo "Finder status=$rc"
tail -15 "$logs/app.log" | cut -c1-240
exit "$rc"
