#!/usr/bin/env bash
# Bounded Dock startup diagnostic (DRM backend only) in the shared prefix-finder-diag prefix. Modelled on
# aqua-vm-finder.sh: checks the Dock hash, requires the staged DSMOS key, starts the compositor, launches Dock
# with the Calculator, Finder and Dock image lists, screenshots the first flush (dock-first) and a stack sample
# at 20 s, then waits for Dock or the timeout (A4D_HARNESS_DOCK_TIMEOUT, default 45 s, 10..600; 124 = Dock was
# still running, the expected result for a healthy agent). Prints DOCK_WINDOWS creates= flushes= titles=.
set -euo pipefail
umask 077
work=$HOME/aqua4darling-work
stage=$work/stage
if [[ ${1:-} == --apple-lsd ]]; then
    if [[ ${2:-} == db || ${2:-} == icons || ${2:-} == dock-launch ]]; then
        export DPREFIX=$work/prefix-apple-$2
        database_mode=icons
        if [[ $2 == db ]]; then database_mode=db; fi
        dock_mode=$2
        set -- --apple-lsd bundles
    else
        export DPREFIX=$work/prefix-apple-lsd-finder
    fi
else
    export DPREFIX=$work/prefix-finder-diag
fi
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland QT_QPA_PLATFORM=wayland
export DBUS_SESSION_BUS_ADDRESS=unix:path=$XDG_RUNTIME_DIR/bus
unset DISPLAY
dock_timeout=${A4D_HARNESS_DOCK_TIMEOUT:-45}
if [[ ${2:-} == lifecycle || ${2:-} == bundles ]]; then
    [[ ${1:-} == --apple-lsd ]] || exit 2
    test -x "$stage/apple-lsd/apple-lsd-list"
    dock_timeout=540
    if [[ ${dock_mode:-} == dock-launch ]]; then dock_timeout=300; fi
fi
if [[ ! $dock_timeout =~ ^[0-9]+$ ]] || ((dock_timeout < 10 || dock_timeout > 600)); then
    echo "A4D_HARNESS_DOCK_TIMEOUT must be an integer from 10 to 600 (got '$dock_timeout')" >&2
    exit 2
fi
exe=/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock
echo "daefa8a250c97dbf4e08e0d36a66b67a82669f811a639ad65608b3159f3cc3bd  $DPREFIX$exe" | sha256sum -c -
keyfile=$work/secrets/dsmos-key
if [[ ! -f $keyfile || $(wc -c < "$keyfile") -ne 64 ]]; then
    echo "$keyfile is missing or not 64 bytes; run harness/vm-stage-dsmos-key.sh on the Mac" >&2
    exit 1
fi
dsmos_key=$(< "$keyfile")
logs=$(mktemp -d "$work/logs/dock-$(date +%Y%m%d-%H%M%S).XXXXXX")
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1
sock=$logs/ws.sock
export SUDO_ASKPASS=$stage/vm-askpass.sh
# shellcheck source=harness/aqua-vm-backend.sh
source "$stage/aqua-vm-backend.sh"
echo "A4D_HARNESS_BACKEND=$(aqua_backend)"
if [[ $(aqua_backend) != drm ]]; then
    echo 'The Dock diagnostic runs on the drm backend only (set A4D_HARNESS_BACKEND=drm)' >&2
    exit 2
fi
if [[ ! -s $stage/dock-images.txt ]]; then
    echo "$stage/dock-images.txt is missing or empty; run harness/vm-stage.sh" >&2
    exit 1
fi
app_pids=()
stock_root=/usr/local/libexec/darling
stock=$stock_root/usr/lib/dyld
prior=$(stat -c %y "$stock")
if [[ -n ${database_mode:-} ]]; then
    system_log=$DPREFIX/var/log/system.log
    system_offset=$(stat -c %s "$system_log" 2>/dev/null || echo 0)
    trace=$DPREFIX/var/log/libtrace_messages.log
    offset=$(stat -c %s "$trace" 2>/dev/null || echo 0)
fi
# shellcheck disable=SC2329 # Invoked by the EXIT trap.
cleanup() {
    rc=$?
    set +e
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1
    for child in "${app_pids[@]}"; do
        kill "$child" 2>/dev/null
        wait "$child"
    done
    aqua_backend_restore || { [[ $rc != 0 ]] || rc=1; }
    if [[ -n ${ws:-} ]]; then
        kill -KILL "$ws" 2>/dev/null
        wait "$ws"
        while read -r owner wid; do
            file=/tmp/aqua-win-$owner-$wid.shm
            if [[ -f $file && -O $file ]]; then rm -- "$file"; fi
        done < <(sed -nE 's/.*OP_(CREATE|FLUSH) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$logs/wayland.log" | sort -u)
    fi
    if [[ -f $lsd ]]; then tail -n "+$((lines + 1))" "$lsd" > "$logs/launchservicesd.log"; fi
    if [[ -n ${database_mode:-} ]]; then
        if [[ $database_mode == icons ]]; then
            grep -aF '[icons]' "$logs/app.log" > "$logs/icons-client.log"
            tail -c "+$((system_offset + 1))" "$system_log" | grep -ai iconservices > "$logs/icons-system.log"
            for file in "$DPREFIX"/var/log/iconservices*.stderr; do
                if [[ -f $file ]]; then cp "$file" "$logs/"; fi
            done
            tail -c "+$((offset + 1))" "$trace" | grep -ai iconservices > "$logs/icons.log"
        fi
        cp "$DPREFIX/var/log/apple-db.stderr" "$logs/apple-db.stderr" || rc=1
        tail -c "+$((offset + 1))" "$trace" | grep -aE '\[(lsd|Dock|apple-db-query) \(' > "$logs/db-trace.log" || rc=1
        if [[ ${dock_mode:-} == dock-launch ]]; then
            tail -c "+$((offset + 1))" "$trace" | grep -aiE 'RunningBoard|RBSLaunch|LSOpen|executeLaunch' > "$logs/launch-trace.log" || true
            if [[ -f $DPREFIX/var/log/apple-runningboardd.stderr ]]; then
                cp "$DPREFIX/var/log/apple-runningboardd.stderr" "$logs/runningboardd.stderr" || rc=1
            fi
        fi
        if [[ $rc == 0 ]]; then
            if [[ ${dock_mode:-} != dock-launch ]]; then
                python3 "$stage/aqua-vm-dock-events.py" "$logs" > "$logs/dock-events.log" || rc=1
            fi
            bash "$stage/aqua-vm-check-db.sh" "$logs" || rc=1
            if [[ $database_mode == icons && ${dock_mode:-} != dock-launch ]]; then
                bash "$stage/aqua-vm-check-icons.sh" "$logs" || rc=1
            fi
        fi
    fi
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
if [[ ${1:-} == --apple-lsd ]]; then
    lsd=$DPREFIX/var/log/apple-launchservicesd.stderr
fi
lines=0
if [[ -f $lsd ]]; then lines=$(wc -l < "$lsd"); fi
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
sample_host() {
    local sample state
    local states=(nominal fair serious critical)
    if [[ ${A4D_HARNESS_THERMAL_STREAM:-0} == 1 ]]; then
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
if [[ ${dock_mode:-} == dock-launch ]]; then
    prefs=$DPREFIX/Users/alp/Library/Preferences
    mkdir -p "$prefs"
    python3 -I - "$prefs/com.apple.dock.plist" <<'PY'
import plistlib, sys
plist = {
    "persistent-apps": [
        {
            "tile-data": {
                "file-data": {
                    "_CFURLString": "/System/Applications/Calculator.app",
                    "_CFURLStringType": 0,
                },
                "file-label": "Calculator",
                "bundle-identifier": "com.apple.calculator",
            },
            "tile-type": "file-tile",
        }
    ],
    "persistent-others": [],
    "show-recents": False,
    "mod-count": 1,
    "version": 1,
}
with open(sys.argv[1], "wb") as f:
    plistlib.dump(plist, f)
PY
    mkdir -p "$DPREFIX/var/db"
    rbs_images="/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices:/usr/lib/libFosl_dynamic.dylib:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")"
    cat > "$DPREFIX/var/db/aqua-runningboard.env" <<EOF
HOME=/Users/alp
USER=alp
LOGNAME=alp
PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin
STUB_VERBOSE=1
A4D_SKYLIGHT_STUB_VERBOSE=1
A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1
A4D_SKYLIGHT_EVENT_PATH=native
A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock
A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/rbs-child-skylight.log
A4D_RBS_CHILD_LOG=/Volumes/SystemRoot$logs/rbs-child.log
DYLD_SHARED_REGION=private
DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld
DARLING_DYLD_CACHE_PROBE_IMAGE=$rbs_images
OBJC_DISABLE_PREOPTIMIZATION=YES
DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib
EOF
    chmod 644 "$DPREFIX/var/db/aqua-runningboard.env"
fi
timeout -k 3 25 darling shell uname -a </dev/null >> "$logs/setup.log" 2>&1
# Darling resets the system version on boot. Restore the same identity as the controls.
version=/System/Library/CoreServices/SystemVersion.plist
probe=$stage/dist/experiments/big-sur-cache
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null >> "$logs/setup.log" 2>&1
timeout -k 2 10 darling shell sw_vers </dev/null >> "$logs/setup.log" 2>&1
grep -Eq '^ProductVersion:[[:space:]]+11\.7\.11$' "$logs/setup.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/setup.log"
aqua_backend_enter "$logs/compositor.pid"
A4D_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" RUST_LOG=info,a4d_windowserver=debug \
    aqua_backend_exec "$work/bin/a4d-windowserver" --socket "$sock" --width 1280 --height 800 > "$logs/wayland.log" 2>&1 &
ws=$!
echo "$ws" > "$logs/compositor.pid"
for ((i=0; i<75; i++)); do
    grep -q "$(aqua_backend_started_pattern)" "$logs/wayland.log" && break
    sleep .2
done
test -S "$sock"
grep -q "$(aqua_backend_started_pattern)" "$logs/wayland.log"
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:/usr/lib/libFosl_dynamic.dylib
images+=:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")
if [[ -s $stage/finder-images.txt ]]; then
    cp "$stage/finder-images.txt" "$logs/"
    images+=:$(paste -sd: "$logs/finder-images.txt")
fi
cp "$stage/dock-images.txt" "$logs/"
images+=:$(paste -sd: "$logs/dock-images.txt")
db_library=
icon_library=
prefs_library=
if [[ ${database_mode:-} == icons ]]; then icon_library=:/usr/local/libexec/libapple-icons-cache.dylib; fi
if [[ ${dock_mode:-} == dock-launch ]]; then
    prefs_library=:/usr/local/libexec/libapple-dock-prefs-shim.dylib
fi
if [[ -n ${database_mode:-} ]]; then
    db_library=:/usr/local/libexec/libapple-db-shim.dylib
fi
timeout -k 3 "$dock_timeout" darling shell /usr/bin/env STUB_VERBOSE=1 A4D_SKYLIGHT_STUB_VERBOSE=1 A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 \
    DYLD_PRINT_LIBRARIES=1 A4D_SKYLIGHT_EVENT_PATH=native "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
    "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/skylight.log" DYLD_SHARED_REGION=private \
    "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib$db_library$icon_library$prefs_library" \
    "DARLING_DSMOS_KEY=$dsmos_key" \
    "$exe" -NSWindowHostsLayersInWindowServer NO -ApplePersistenceIgnoreState YES </dev/null > "$logs/app.log" 2>&1 &
app=$!
if [[ ${2:-} == lifecycle || ${2:-} == bundles ]]; then
    app_pids=("$app")
    if [[ ${dock_mode:-} == dock-launch ]]; then
        # shellcheck source=harness/aqua-vm-dock-launch.sh
        source "$stage/aqua-vm-dock-launch.sh"
        run_dock_launch
        exit 0
    fi
    # shellcheck source=harness/aqua-vm-lifecycle.sh
    source "$stage/aqua-vm-lifecycle.sh"
    run_lifecycle "$2"
    if [[ -n ${database_mode:-} ]]; then
        # Query from a new client with neither app running in the process list.
        timeout -k 2 15 darling shell /usr/bin/env DYLD_SHARED_REGION=private \
            "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
            "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
            "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib$db_library" \
            "/Volumes/SystemRoot$stage/apple-lsd/apple-db-query" </dev/null \
            > "$logs/db-query.log" 2> "$logs/db-query.stderr"
        cat "$logs/db-query.log"
        session_alive
    fi
    exit 0
fi
sample_dock_stack() {
    local stack_log=$1 maps_log=$2 pid
    kill -0 "$app" 2>/dev/null || return 0
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
    if [[ $pid =~ ^[0-9]+$ ]]; then
        local -x SUDO_ASKPASS=$stage/vm-askpass.sh
        timeout -k 2 5 sudo -A cat "/proc/$pid/maps" > "$logs/$maps_log" 2>&1 || true
        timeout -k 2 12 sudo -A gdb -q -nx -batch -iex 'set debuginfod enabled off' \
            -p "$pid" -x "$stage/aqua-vm-lock-sample.gdb" > "$logs/$stack_log" 2>&1 || true
    fi
}
first_seen=0
sampled=0
launched=$SECONDS
while kill -0 "$app" 2>/dev/null; do
    sample_host
    if ((!first_seen)) && grep -q 'OP_FLUSH' "$logs/wayland.log"; then
        first_seen=1
        aqua_snap "$sock" dock-first 8 || true
    fi
    if ((!sampled && SECONDS - launched >= 20)); then
        sampled=1
        if kill -0 "$app" 2>/dev/null; then
            aqua_snap "$sock" dock 8 || true
            sample_dock_stack stack.log maps.log
        fi
    fi
    sleep .5
done
rc=0
wait "$app" || rc=$?
sample_host
echo "Dock status=$rc"
tail -15 "$logs/app.log" | cut -c1-240
creates=$(grep -c 'OP_CREATE' "$logs/wayland.log" || true)
flushes=$(grep -c 'OP_FLUSH' "$logs/wayland.log" || true)
titles=$(grep -c 'OP_TITLE' "$logs/wayland.log" || true)
echo "DOCK_WINDOWS creates=$creates flushes=$flushes titles=$titles"
exit "$rc"
