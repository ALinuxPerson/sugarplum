#!/usr/bin/env bash
# Bounded Dock startup diagnostic (DRM backend only) in prefix-finder-diag (assembled on demand with the finder layer). Modelled on
# sugarplum-vm-finder.sh: checks the Dock hash, requires the staged DSMOS key, starts the compositor, launches Dock
# with the Calculator, Finder and Dock image lists, screenshots the first flush (dock-first) and a stack sample
# at 20 s, then waits for Dock or the timeout (SUGARPLUM_HARNESS_DOCK_TIMEOUT, default 45 s, 10..600; 124 = Dock was
# still running, the expected result for a healthy agent). Prints DOCK_WINDOWS creates= flushes= titles=.
#
# With --apple-lsd, `lifecycle`, `bundles`, `db`, `icons` and `dock-launch` run their own steps against Dock instead. All but
# dock-launch start Calculator and TextEdit themselves (sugarplum-vm-lifecycle.sh). dock-launch (sugarplum-vm-dock-launch.sh)
# starts Calculator with a click on its Dock tile, and Finder.
#
# Dock and every app a mode starts are on Apple's own SkyLight, through the Mach relay and the readback library. As in
# sugarplum-vm-finder.sh, a run in which Dock was started ends with the report and the APPLE_SKYLIGHT_* lines. It fails unless
# each app that was started loaded Apple's SkyLight; a degraded result does not change the exit status.
set -euo pipefail
umask 077
work=$HOME/sugarplum-work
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
dock_timeout=${SUGARPLUM_HARNESS_DOCK_TIMEOUT:-45}
if [[ ${2:-} == lifecycle || ${2:-} == bundles ]]; then
    [[ ${1:-} == --apple-lsd ]] || exit 2
    test -x "$stage/apple-lsd/apple-lsd-list"
    dock_timeout=540
    if [[ ${dock_mode:-} == dock-launch ]]; then dock_timeout=300; fi
fi
if [[ ! $dock_timeout =~ ^[0-9]+$ ]] || ((dock_timeout < 10 || dock_timeout > 600)); then
    echo "SUGARPLUM_HARNESS_DOCK_TIMEOUT must be an integer from 10 to 600 (got '$dock_timeout')" >&2
    exit 2
fi
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
# shellcheck source=sugarplum-vm-trace.sh
source "$stage/sugarplum-vm-trace.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$stage/sugarplum-vm-apple-skylight.sh"
aqua_prefix_ensure finder "$DPREFIX"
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
# shellcheck source=harness/sugarplum-vm-backend.sh
source "$stage/sugarplum-vm-backend.sh"
echo "SUGARPLUM_HARNESS_BACKEND=$(aqua_backend)"
if [[ $(aqua_backend) != drm ]]; then
    echo 'The Dock diagnostic runs on the drm backend only (set SUGARPLUM_HARNESS_BACKEND=drm)' >&2
    exit 2
fi
if [[ ! -s $stage/dock-images.txt ]]; then
    echo "$stage/dock-images.txt is missing or empty; run it through just vm-test" >&2
    exit 1
fi
app_pids=()
# For the verdict (sugarplum-vm-apple-skylight.sh).
apps=(dock) # each mode adds the ones it starts
mode=${dock_mode:-dock}
windows_up=0 # 1 once every app of the mode has a drawn window
app_end='Dock was not started'
# The routines the apps ask for that the server is known to leave unhandled, as in sugarplum-vm-finder.sh.
apple_skylight_expected_unhandled=(HWCaptureWindowListToIOSurface)
keyboard_layout=${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-us}
stock_root=/usr/local/libexec/darling
stock=$stock_root/usr/lib/dyld
prior=$(stat -c %y "$stock")
if [[ -n ${database_mode:-} ]]; then
    system_log=$DPREFIX/var/log/system.log
    system_offset=$(stat -c %s "$system_log" 2>/dev/null || echo 0)
    trace=$DPREFIX/var/log/libtrace_messages.log
    offset=$(stat -c %s "$trace" 2>/dev/null || echo 0)
fi
if [[ ${database_mode:-} == icons ]]; then
    # In a new prefix the icon store has no index, and Dock's lookups miss (sugarplum-vm-check-icons.sh).
    icon_store=cold
    if [[ -s $DPREFIX/var/db/aqua-icon-cache/com.apple.iconservices/store.index ]]; then icon_store=warm; fi
    echo "$icon_store" > "$logs/icon-store.txt"
fi
# shellcheck disable=SC2329 # Invoked by the EXIT trap.
cleanup() {
    rc=$?
    set +e
    how_it_ended() { # APP HOST_PID: adds to $app_end
        if kill -0 "$2" 2>/dev/null; then
            app_end+="$1 was running at the end of the run. "
        else
            wait "$2"
            app_end+="$1 exited rc=$?. "
        fi
    }
    if [[ -n ${app:-} ]]; then
        app_end=
        how_it_ended Dock "$app"
        if [[ -n ${finder_host_pid:-} ]]; then how_it_ended Finder "$finder_host_pid"; fi
        snapshot_processes "$logs/failed-processes.txt"
    fi
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1
    cp -f "$DPREFIX$relay_errlog" "$logs/relay-launchd.log" 2>/dev/null
    relay_uninstall "$DPREFIX"
    for child in "${app_pids[@]}"; do
        kill "$child" 2>/dev/null
        wait "$child"
    done
    aqua_backend_restore || { [[ $rc != 0 ]] || rc=1; }
    if [[ -n ${ws:-} ]]; then
        kill -KILL "$ws" 2>/dev/null
        wait "$ws"
        while read -r owner wid; do
            file=/tmp/sugarplum/surfaces/$owner-$wid.shm
            if [[ -f $file && -O $file ]]; then rm -- "$file"; fi
        done < <(sed -nE 's/.*window (created|flushed) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$logs/wayland.log" | sort -u)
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
                python3 "$stage/sugarplum-vm-dock-events.py" "$logs" > "$logs/dock-events.log" || rc=1
            fi
            bash "$stage/sugarplum-vm-check-db.sh" "$logs" || rc=1
            if [[ $database_mode == icons && ${dock_mode:-} != dock-launch ]]; then
                bash "$stage/sugarplum-vm-check-icons.sh" "$logs" || rc=1
            fi
        fi
    fi
    rm -f "$sock"
    if [[ -f $logs/app.log ]]; then apple_skylight_report; fi
    after=$(stat -c %y "$stock")
    echo "Stock dyld mtime before=$prior after=$after"
    [[ $prior == "$after" ]] || rc=1
    # Dock's output, and that of each app the mode started, which is in a directory of its own.
    for app_log in "$logs/app.log" "$logs"/*/app.log; do
        [[ -f $app_log ]] || continue
        name=dock
        if [[ $app_log != "$logs/app.log" ]]; then name=$(basename "${app_log%/app.log}"); fi
        apple_skylight_image_line "$name" "$app_log" || { [[ $rc != 0 ]] || rc=1; }
    done
    if [[ -f $logs/app.log ]]; then apple_skylight_verdict "$logs/windowserver.log"; fi
    exit "$rc"
}
lsd=$DPREFIX/var/log/sugarplum-launchservicesd.log
if [[ ! -f $lsd && -f $DPREFIX/private/var/log/sugarplum-launchservicesd.log ]]; then
    lsd=$DPREFIX/private/var/log/sugarplum-launchservicesd.log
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
    if [[ ${SUGARPLUM_HARNESS_THERMAL_STREAM:-0} == 1 ]]; then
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
if [[ ${dock_mode:-} == dock-launch ]]; then source "$stage/sugarplum-vm-dock-setup.sh"; fi
apple_skylight_forget_windows com.apple.calculator com.apple.finder com.apple.TextEdit
apple_skylight_keyboard_layout "$keyboard_layout"
# The images of launchservicesd, from the same list: the relay tells it which app is in front.
relay_install "$DPREFIX" "$sock" "$logs/mach-relay.log" "$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")"
aqua_backend_enter "$logs/compositor.pid"
SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT="$keyboard_layout" SUGARPLUM_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" \
    SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug \
    aqua_backend_exec "${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}" --socket "$sock" --width 1280 --height 800 > "$logs/wayland.log" 2>&1 &
ws=$!
echo "$ws" > "$logs/compositor.pid"
for ((i=0; i<75; i++)); do
    grep -q "$(aqua_backend_started_pattern)" "$logs/wayland.log" && break
    sleep .2
done
test -S "$sock"
grep -q "$(aqua_backend_started_pattern)" "$logs/wayland.log"
# The relay connects to the compositor as launchd loads its job, so Darling boots after the compositor.
timeout -k 3 25 darling shell uname -a </dev/null >> "$logs/setup.log" 2>&1
# Darling resets the system version on boot. Restore the same identity as the controls.
version=/System/Library/CoreServices/SystemVersion.plist
probe=$stage/dist/experiments/big-sur-cache
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null >> "$logs/setup.log" 2>&1
timeout -k 2 10 darling shell sw_vers </dev/null >> "$logs/setup.log" 2>&1
grep -Eq '^ProductVersion:[[:space:]]+11\.7\.11$' "$logs/setup.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/setup.log"
relay_wait "$logs/mach-relay.log" || { echo 'the relay did not start (see relay-launchd.log)' >&2; exit 1; }
aqua_check_binaries "$ws" "$DPREFIX"
images=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
images+=:/usr/lib/libFosl_dynamic.dylib
images+=:$(paste -sd: "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt")
if [[ -s $stage/finder-images.txt ]]; then
    cp "$stage/finder-images.txt" "$logs/"
    images+=:$(paste -sd: "$logs/finder-images.txt")
fi
cp "$stage/dock-images.txt" "$logs/"
images+=:$(paste -sd: "$logs/dock-images.txt"):$apple_skylight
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
# shellcheck source=harness/tests/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck disable=SC2034 # read by readback_setup here and by launch() for the apps of sugarplum-vm-lifecycle.sh
launch_readback=1
readback_setup "$logs"
# Not debug for the bitmap module: it would write every frame of Dock's screen-sized window to a file.
dock_log=info,${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug,sugarplum_layer_readback::bitmap=info}
SUGARPLUM_HARNESS_APP_LOG=${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug} # for launch()
trace_setup "$logs/trace"
# The database check counts Dock's debug-level "Loaded LS database" message, so a database run turns debug os_log on
# for the Dock process alone, whatever SUGARPLUM_HARNESS_OS_LOG_DEBUG says (launchservicesd, lsd and
# the other apps stay quiet; for the icon services see sugarplum-vm-icons.sh).
dock_os_log_env=("${os_log_env[@]}")
if [[ -n ${database_mode:-} ]]; then dock_os_log_env=(OS_ACTIVITY_MODE=debug); fi
timeout -k 3 "$dock_timeout" darling shell /usr/bin/env STUB_VERBOSE=1 "SUGARPLUM_LOG=$dock_log" \
    DYLD_PRINT_LIBRARIES=1 "${dock_os_log_env[@]}" "${readback_env[@]}" DYLD_SHARED_REGION=private \
    "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib$db_library$icon_library$prefs_library$trace_inserts$readback_inserts" \
    ${trace_env[@]+"${trace_env[@]}"} \
    "DARLING_DSMOS_KEY=$dsmos_key" \
    "$exe" -NSWindowHostsLayersInWindowServer NO -ApplePersistenceIgnoreState YES </dev/null > "$logs/app.log" 2>&1 &
app=$!
if [[ ${2:-} == lifecycle || ${2:-} == bundles ]]; then
    app_pids=("$app")
    if [[ ${dock_mode:-} == dock-launch ]]; then
        # shellcheck source=harness/sugarplum-vm-dock-launch.sh
        source "$stage/sugarplum-vm-dock-launch.sh"
        run_dock_launch
        exit 0
    fi
    # shellcheck source=harness/sugarplum-vm-lifecycle.sh
    source "$stage/sugarplum-vm-lifecycle.sh"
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
            -p "$pid" -x "$stage/sugarplum-vm-lock-sample.gdb" > "$logs/$stack_log" 2>&1 || true
    fi
}
# A screenshot, and the window list aw-<label>.json.
snapshot() {
    aqua_snap "$sock" "$1" 8 || true
    apple_skylight_window_list "$sock" "$1" || true
}
first_seen=0
sampled=0
launched=$SECONDS
while kill -0 "$app" 2>/dev/null; do
    sample_host
    if ((!first_seen)) && grep -q 'window flushed' "$logs/wayland.log"; then
        first_seen=1
        windows_up=1
        snapshot dock-first
    fi
    if ((!sampled && SECONDS - launched >= 20)); then
        sampled=1
        if kill -0 "$app" 2>/dev/null; then
            snapshot dock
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
creates=$(grep -c 'window created' "$logs/wayland.log" || true)
flushes=$(grep -c 'window flushed' "$logs/wayland.log" || true)
titles=$(grep -c 'window titled' "$logs/wayland.log" || true)
echo "DOCK_WINDOWS creates=$creates flushes=$flushes titles=$titles"
exit "$rc"
