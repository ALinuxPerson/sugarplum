#!/usr/bin/env bash
# Bounded Finder startup diagnostic on a dedicated copy of the idle VM prefix.
set -euo pipefail
umask 077
work=$HOME/aqua4darling-work
stage=$work/stage
if [[ ${1:-} == --apple-lsd ]]; then
    export DPREFIX=$work/prefix-apple-lsd-finder
else
    export DPREFIX=$work/prefix-finder-diag
fi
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
export SUDO_ASKPASS=$stage/vm-askpass.sh
# shellcheck source=harness/aqua-vm-backend.sh
source "$stage/aqua-vm-backend.sh"
echo "A4D_HARNESS_BACKEND=$(aqua_backend)"
app_pids=()
stock_root=/usr/local/libexec/darling
stock=$stock_root/usr/lib/dyld
prior=$(stat -c %y "$stock")
# shellcheck disable=SC2329 # Invoked by the EXIT trap.
cleanup() {
    rc=$?
    set +e
    if [[ ${kde_shortcuts_need_restore:-0} == 1 ]] && ! restore_kde_shortcuts; then
        [[ $rc != 0 ]] || rc=1
    fi
    if [[ -n ${binding_trace:-} ]]; then
        kill -INT "$binding_trace" 2>/dev/null
        wait "$binding_trace"
    fi
    timeout -k 2 10 darling shutdown </dev/null >> "$logs/setup.log" 2>&1
    for child in "${app_pids[@]}"; do
        kill "$child" 2>/dev/null
        wait "$child"
    done
    if [[ $(aqua_backend) == drm ]]; then
        aqua_backend_restore || { [[ $rc != 0 ]] || rc=1; }
    fi
    if [[ -n ${ws:-} ]]; then
        if [[ $(aqua_backend) == drm ]]; then
            kill -KILL "$ws" 2>/dev/null
        else
            kill "$ws"
        fi
        wait "$ws"
        while read -r owner wid; do
            file=/tmp/aqua-win-$owner-$wid.shm
            if [[ -f $file && -O $file ]]; then rm -- "$file"; fi
        done < <(sed -nE 's/.*OP_(CREATE|FLUSH) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$logs/wayland.log" | sort -u)
    fi
    if [[ -f $lsd ]]; then tail -n "+$((lines + 1))" "$lsd" > "$logs/launchservicesd.log"; fi
    if [[ -n ${cas_log:-} ]]; then apple_focus_log > "$logs/cas.log"; fi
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
    cas_log=$DPREFIX/var/log/libtrace_messages.log
    read -r cas_inode cas_start < <(stat -c "%i %s" "$cas_log" 2>/dev/null || echo "0 0")
    # Read only this run's check-ins and ownership changes, excluding the
    # unrelated system log and the previous run's front app.
    apple_focus_log() {
        # Darling rotates libtrace at midnight.
        local offset=$cas_start
        if [[ $(stat -c %i "$cas_log") != "$cas_inode" ]]; then offset=0; fi
        tail -c "+$((offset + 1))" "$cas_log" |
            grep -aE 'launchservices/cas .* (CHECKIN:0x|Making App:.*into menu bar owning process|Calling block with kLSNotify(Became|Lost)Frontmost)' |
            cut -c1-240
    }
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
stage_data_volume() {
    local data=$DPREFIX/System/Volumes/Data directory name target link
    local entries=()
    for directory in "$DPREFIX" "$DPREFIX/System" "$DPREFIX/System/Volumes" "$data"; do
        if [[ -L $directory || ( -e $directory && ! -d $directory ) ]]; then
            echo "Unexpected Finder prefix path: $directory" >&2
            return 1
        fi
    done
    for name in Applications Developer Library Network System Users Volumes bin cores dev etc home opt private proc sbin tmp usr var; do
        if [[ ! -e $DPREFIX/$name && ! -L $DPREFIX/$name && ! -e $stock_root/$name && ! -L $stock_root/$name ]]; then
            continue
        fi
        target=../../../$name
        link=$data/$name
        if [[ -L $link && $(readlink -- "$link") == "$target" ]]; then
            continue
        fi
        if [[ -e $link || -L $link ]]; then
            echo "Unexpected existing Finder Data entry: $link" >&2
            return 1
        fi
        entries+=("$name")
    done
    # The upper directory masks Darling's lower Data symlink. Resolve each
    # forwarder from inside the mounted Darling root to include both layers.
    (umask 022; mkdir -p -- "$data")
    for name in "${entries[@]}"; do
        ln -sT -- "../../../$name" "$data/$name"
    done
}
stage_progress_configuration() {
    /usr/bin/python3 - "$stock_root" "$DPREFIX" <<'PY'
import os
from pathlib import Path
import plistlib
import sys
import tempfile

stock_root, prefix = map(Path, sys.argv[1:])
path = Path("System/Library/LaunchDaemons/com.apple.FileCoordination.plist")
destination = prefix / path
service = "com.apple.ProgressReporting"

def load_plist(file):
    with file.open("rb") as stream:
        return plistlib.load(stream)

for parent in (prefix, prefix / "System", prefix / "System/Library", destination.parent):
    if parent.is_symlink() or (parent.exists() and not parent.is_dir()):
        sys.exit(f"Unexpected Finder prefix path: {parent}")

expected = load_plist(stock_root / path)
services = expected.get("MachServices")
if not isinstance(services, dict) or services.get(service) is not True:
    sys.exit(f"Expected enabled {service} in the stock file coordination plist")
del services[service]
expected_bytes = plistlib.dumps(expected)

if not os.path.lexists(destination):
    os.umask(0o022)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=destination.parent) as staged:
        staged.write(expected_bytes)
        staged.flush()
        os.fchmod(staged.fileno(), 0o644)
        try:
            os.link(staged.name, destination)
        except FileExistsError:
            pass  # A concurrent install must pass the same verification.

if destination.is_symlink() or not destination.is_file():
    sys.exit(f"Unexpected Finder file coordination path: {destination}")
if plistlib.dumps(load_plist(destination)) != expected_bytes:
    sys.exit(f"Conflicting Finder file coordination plist: {destination}")
print(f"Finder file coordination plist verified: omitted only MachServices.{service}")
PY
}
sample_host
folder=/Users/$(id -un)/FinderTest
A4D_HARNESS_GOTO_PATH=${A4D_HARNESS_GOTO_PATH:-$folder}
browse=${A4D_HARNESS_FINDER_BROWSE:-0}
menus=0
if [[ ${A4D_HARNESS_MODE:-} == menus ]]; then
    [[ $(aqua_backend) == drm ]] || exit 2
    menus=1
    browse=1
fi
finder_timeout=45
finder_args=()
if [[ $browse == 1 ]]; then
    finder_timeout=135
    if ((menus)); then finder_timeout=240; fi
    # A previous interrupted run may have saved FinderTest above the modal iCloud alert.
    finder_args=(-QuitMenuItem YES -ApplePersistenceIgnoreState YES)
    alpha_point=${A4D_HARNESS_FINDER_ALPHA_POINT:-379,208}
    case ${A4D_HARNESS_FINDER_BROWSE_ARROW:-right} in
        right) browse_arrow=106 ;;
        down) browse_arrow=108 ;;
        *) echo 'A4D_HARNESS_FINDER_BROWSE_ARROW must be right or down' >&2; exit 2 ;;
    esac
    if [[ ! $alpha_point =~ ^[0-9]{1,4},[0-9]{1,3}$ ]]; then
        echo 'A4D_HARNESS_FINDER_ALPHA_POINT must be an x,y compositor coordinate' >&2
        exit 2
    fi
    if [[ $A4D_HARNESS_GOTO_PATH != "$folder" ]]; then
        echo "The Finder browse test expects $folder" >&2
        exit 2
    fi
fi
if [[ $A4D_HARNESS_GOTO_PATH != /* || ! $A4D_HARNESS_GOTO_PATH =~ ^[A-Za-z0-9/._\ -]+$ ]]; then
    echo "Invalid A4D_HARNESS_GOTO_PATH '$A4D_HARNESS_GOTO_PATH': must start with / and use only [A-Za-z0-9/._ -]" >&2
    exit 2
fi
echo "goto_path=$A4D_HARNESS_GOTO_PATH"
mkdir -p "$DPREFIX$folder/Subfolder"
touch "$DPREFIX$folder"/{Alpha,Bravo}.txt
if [[ ${A4D_HARNESS_FINDER_DATA_MAPPING:-1} == 1 ]]; then
    stage_data_volume
fi
stage_progress_configuration >> "$logs/setup.log" 2>&1
timeout -k 3 25 darling shell uname -a </dev/null >> "$logs/setup.log" 2>&1
if [[ ${A4D_HARNESS_FINDER_DATA_MAPPING:-1} == 1 ]]; then
    # shellcheck disable=SC2016 # Expanded inside Darling's bash.
    timeout -k 2 10 darling shell /bin/bash -c '
        set -eu
        data=/System/Volumes/Data
        folder=$1
        if [[ ! -d $data || -L $data ]]; then
            echo "Finder Data verification failed: $data is not a real directory" >&2
            exit 1
        fi
        for name in Alpha.txt Bravo.txt Subfolder; do
            root_path=$folder/$name
            data_path=$data$root_path
            if [[ ! -r $root_path || ! -r $data_path || ! $root_path -ef $data_path ]]; then
                echo "Finder Data verification failed: $root_path and $data_path do not resolve to the same readable entry" >&2
                exit 1
            fi
        done
        printf "Finder Data directory verified: %s and %s%s resolve to the same FinderTest entries\n" "$folder" "$data" "$folder"
    ' finder-data "$folder" </dev/null >> "$logs/setup.log" 2>&1
fi
# Darling resets the system version on boot. Restore the same identity as the controls.
version=/System/Library/CoreServices/SystemVersion.plist
probe=$stage/dist/experiments/big-sur-cache
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null >> "$logs/setup.log" 2>&1
timeout -k 2 10 darling shell sw_vers </dev/null >> "$logs/setup.log" 2>&1
grep -Eq '^ProductVersion:[[:space:]]+11\.7\.11$' "$logs/setup.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/setup.log"
if [[ ${A4D_HARNESS_CHECK_FREADLINK:-0} == 1 ]]; then
    timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/freadlink-probe" </dev/null
fi
aqua_backend_enter "$logs/compositor.pid"
A4D_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" RUST_LOG=info,a4d_windowserver=debug \
    aqua_backend_exec "$work/bin/a4d-windowserver" --socket "$sock" --width 1280 --height 800 > "$logs/wayland.log" 2>&1 &
ws=$!
echo "$ws" > "$logs/compositor.pid"
start_checks=60
if [[ $(aqua_backend) == drm ]]; then start_checks=75; fi
for ((i=0; i<start_checks; i++)); do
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
tracer=/usr/lib/libdarling_crash_trace.dylib
if [[ ${A4D_HARNESS_CHECK_FINDER_PAGE:-0} == 1 ]]; then
    test -f "$stage/libfinder-page-trace.dylib"
    tracer=/Volumes/SystemRoot$stage/libfinder-page-trace.dylib
fi
timeout -k 3 "$finder_timeout" darling shell /usr/bin/env "A4D_SKYLIGHT_APPLE_LSD=${A4D_SKYLIGHT_APPLE_LSD:-0}" STUB_VERBOSE=1 A4D_SKYLIGHT_STUB_VERBOSE=1 A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 \
    DYLD_PRINT_LIBRARIES=1 A4D_SKYLIGHT_EVENT_PATH=native "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
    "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/skylight.log" DYLD_SHARED_REGION=private \
    "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES="$tracer":/usr/lib/libaqua-app-metadata-test.dylib \
    "DARLING_DSMOS_KEY=$dsmos_key" \
    "$exe" -NSWindowHostsLayersInWindowServer NO "${finder_args[@]}" "$folder" </dev/null > "$logs/app.log" 2>&1 &
app=$!
# shellcheck source=harness/aqua-vm-input.sh
source "$stage/aqua-vm-input.sh"
# The optional input sequence is specific to the configured VM's US keyboard.
keys() {
    kill -0 "$app" 2>/dev/null || return 1
    aqua_input 12 keys "$@"
}
block_kde_shortcuts() {
    timeout -k 1 3 gdbus call --session --dest org.kde.kglobalaccel \
        --object-path /kglobalaccel --method org.kde.KGlobalAccel.blockGlobalShortcuts "$1"
}
restore_kde_shortcuts() {
    if ! block_kde_shortcuts false; then
        echo 'Failed to restore KDE global shortcuts' >&2
        return 1
    fi
    kde_shortcuts_need_restore=0
    echo 'KDE global shortcuts restored'
}
send_finder_quit() {
    local status=0
    if [[ $(aqua_backend) == drm ]]; then
        echo 'KDE shortcut blocking skipped (drm backend)'
        keys 125 16 -16 -125 || status=$?
        return "$status"
    fi
    # Restore even if the request reaches KDE but its reply times out.
    kde_shortcuts_need_restore=1
    if block_kde_shortcuts true; then
        echo 'KDE global shortcuts blocked for Finder Command-Q'
        keys 125 16 -16 -125 || status=$?
    else
        status=$?
        echo 'Failed to block KDE global shortcuts for Finder Command-Q' >&2
    fi
    restore_kde_shortcuts || return 1
    return "$status"
}
wait_for_event() {
    local pattern=$1 first_line=${2:-1} checks=${3:-24} n
    for ((n=0; n<checks; n++)); do
        sample_host
        kill -0 "$app" 2>/dev/null || return 1
        tail -n "+$first_line" "$logs/wayland.log" | grep -E "$pattern" >/dev/null && return 0
        sleep .2
    done
    echo "Missing Finder event: $pattern"
    return 1
}
mouse() {
    aqua_input 18 mouse "$logs/wayland.log" "$@"
}
snapshot() {
    aqua_snap "$sock" "$1" 8 && [[ -s $logs/$1.png ]]
}
sample_finder_stack() {
    local stack_log=$1 maps_log=$2 pid
    kill -0 "$app" 2>/dev/null || return 0
    if [[ -n ${binding_trace:-} ]] && kill -0 "$binding_trace" 2>/dev/null; then
        return 0
    fi
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
    if [[ $pid =~ ^[0-9]+$ ]]; then
        local -x SUDO_ASKPASS=$stage/vm-askpass.sh
        timeout -k 2 5 sudo -A cat "/proc/$pid/maps" > "$logs/$maps_log" 2>&1 || true
        timeout -k 2 12 sudo -A gdb -q -nx -batch -iex 'set debuginfod enabled off' \
            -p "$pid" -x "$stage/aqua-vm-lock-sample.gdb" > "$logs/$stack_log" 2>&1 || true
    fi
}
wait_for_finder_exit() {
    local checks=$1 n
    for ((n=0; n<checks; n++)); do
        sample_host
        kill -0 "$app" 2>/dev/null || return 0
        sleep .25
    done
    ! kill -0 "$app" 2>/dev/null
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
    local alert=$1
    export SUDO_ASKPASS=$stage/vm-askpass.sh
    aqua_backend_maximize
    sleep 1
    kill -0 "$app" 2>/dev/null || return 0
    # Click OK in the iCloud Drive warning, then Command-Shift-G.
    mouse 640,398
    wait_for_event "OP_RELEASE .*wid=$alert$" || return 0
    sleep 1
    aqua_snap "$sock" after-alert 8 || true
    keys 125 42 34 -34 -42 -125
    wait_for_event 'OP_TITLE .*title="Go to Folder"' || return 0
    sleep 1
    # Select the previous entry and type $A4D_HARNESS_GOTO_PATH.
    # shellcheck disable=SC2046 # path_keys output is word-split on purpose.
    keys 125 30 -30 -125 $(path_keys "$A4D_HARNESS_GOTO_PATH")
    sample_host
    aqua_snap "$sock" go-to-folder 8 || true
    if [[ ${A4D_HARNESS_FINDER_BINDING_TRACE:-0} == 1 ]]; then
        start_binding_trace
    fi
    if [[ $browse == 1 ]]; then
        first_folder_line=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    fi
    keys 28 -28
    sleep 3
    if kill -0 "$app" 2>/dev/null; then
        aqua_snap "$sock" after-return 8 || true
    fi
}
browse_test_folder() {
    local first_line
    wait_for_event 'OP_TITLE .*title="FinderTest"$' "$first_folder_line" || return 1
    snapshot browse-folder || return 1
    echo "Finder browse pointer click at $alpha_point"
    mouse "$alpha_point" || return 1
    sleep .8
    snapshot browse-selected || return 1
    keys "$browse_arrow" "-$browse_arrow" || return 1
    sleep .8
    snapshot browse-keyboard || return 1
    keys 31 -31 || return 1
    sleep .5
    first_line=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    keys 125 24 -24 -125 || return 1
    wait_for_event 'OP_TITLE .*title="Subfolder"$' "$first_line" || return 1
    sleep .8
    snapshot browse-subfolder || return 1
    first_line=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    keys 125 26 -26 -125 || return 1
    wait_for_event 'OP_TITLE .*title="FinderTest"$' "$first_line" || return 1
    sleep .8
    snapshot browse-return || return 1
    send_finder_quit || return 1
    browse_quit_sent=1
    echo 'Finder browse sent Command-Q'
    if wait_for_finder_exit 48; then return 0; fi
    browse_quit_stalled=1
    echo 'Finder remains alive 12 seconds after Command-Q'
    sample_finder_stack stack.log maps.log
    if ! wait_for_finder_exit 24; then
        sample_finder_stack stack-late.log maps-late.log
    fi
}
desktop_seen=0
for ((i=0; i<80; i++)); do
    sample_host
    kill -0 "$app" 2>/dev/null || break
    if (( !desktop_seen )) && grep -q 'OP_FLUSH .*size=1280x800 ' "$logs/wayland.log"; then
        desktop_seen=1
        aqua_snap "$sock" desktop 8 || true
    fi
    if [[ ${A4D_HARNESS_FINDER_INPUT:-0} == 1 && $folder == /Users/alp/FinderTest ]]; then
        alert=$(sed -nE 's/.*OP_FLUSH .*wid=([0-9]+) pos=\(510,148\) size=260x284 .*seq=3$/\1/p' "$logs/wayland.log" | tail -1)
        if [[ -n $alert ]]; then
            open_test_folder "$alert"
            if ((menus)); then
                if [[ -z ${first_folder_line:-} ]]; then
                    snapshot finder-stopped
                    echo "Finder did not reach Go to Folder" >&2
                    exit 1
                fi
                # shellcheck source=harness/aqua-vm-menus.sh
                source "$stage/aqua-vm-menus.sh"
                run_menus
                exit 0
            elif [[ $browse == 1 && -n ${first_folder_line:-} ]]; then
                browse_test_folder || echo 'Finder browse stopped before Command-Q' >&2
            fi
            break
        fi
    fi
    sleep .25
done
if ((menus)); then echo "Finder alert never appeared" >&2; exit 1; fi
if kill -0 "$app" 2>/dev/null; then
    aqua_snap "$sock" finder 8 || true
    if [[ ${browse_quit_stalled:-0} != 1 ]]; then
        sample_finder_stack stack.log maps.log
        if [[ $browse == 1 && -n ${first_folder_line:-} ]] &&
            ! wait_for_event 'OP_TITLE .*title="FinderTest"$' "$first_folder_line" 30; then
            sample_finder_stack stack-late.log maps-late.log
        fi
    fi
fi
rc=0
wait "$app" || rc=$?
sample_host
echo "Finder status=$rc"
tail -15 "$logs/app.log" | cut -c1-240
if [[ $browse == 1 && $rc == 0 ]]; then
    if [[ ${browse_quit_stalled:-0} == 1 ]]; then
        echo 'Finder exited after the 12-second quit wait' >&2
        rc=1
    elif [[ ${browse_quit_sent:-0} == 1 ]]; then
        echo 'Finder browse completed the input sequence and Finder exited cleanly'
    else
        echo 'Finder exited before the browse input sequence completed' >&2
        rc=1
    fi
fi
exit "$rc"
