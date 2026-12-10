#!/usr/bin/env bash
set -Eeuo pipefail

project=$HOME/aqua4darling
work=$HOME/aqua4darling-work
stamp=$(date +%Y%m%d-%H%M%S)
logs=$work/logs
probe_binary=$project/dist/experiments/big-sur-cache/dyld-cache-probe
media=$project/media/20G1443
cache_dir=/Volumes/SystemRoot$media/dyld
app=/Volumes/SystemRoot$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator
calculate=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate
oauth=/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth
appkit=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit
remote_view_services=/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$calculate
experiment='Big Sur Calculator, Apple Calculate, Darling AppKit'
case ${1:-} in
    --with-oauth)
        selection=$calculate:$oauth
        experiment='Big Sur Calculator, Apple Calculate and OAuth, Darling AppKit'
        ;;
    --with-apple-appkit)
        selection=$calculate:$oauth:$appkit
        experiment='Big Sur Calculator, Apple Calculate, OAuth and AppKit'
        ;;
    --with-remote-view-services)
        selection=$calculate:$oauth:$appkit:$remote_view_services
        experiment='Big Sur Calculator, Apple Calculate, OAuth, AppKit and RemoteViewServices'
        ;;
esac
test_input=${2:-}
for image in "${@:3}"; do
    if [[ $image != /* || $image == *:* ]]; then
        printf 'Expected an absolute cache install name, got %s\n' "$image" >&2
        exit 2
    fi
    selection+=":$image"
done
log=$logs/intel-cache-probe-$stamp.log
export DPREFIX=$work/prefix-intel-cache-$stamp

for name in DISPLAY XAUTHORITY; do
    value=$(systemctl --user show-environment | sed -n "s/^$name=//p")
    export "$name=$value"
done
unset WAYLAND_DISPLAY
xdpyinfo >/dev/null

mkdir -p "$logs"
exec > >(tee "$log") 2>&1
cat "$work/installed-commit"
printf 'Selected cache images %s\n' "$selection"
sha256sum "$probe_binary" /usr/local/libexec/darling/usr/lib/dyld
grep -aqF DARLING_DYLD_CACHE_PROBE_IMAGE "$probe_binary"
test -r "$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator"
test -r "$media/dyld/dyld_shared_cache_x86_64"

xephyr_pid=
cleanup() {
    timeout -k 2 8 darling shutdown </dev/null >/dev/null 2>&1 || true
    if [[ -n "$xephyr_pid" ]]; then
        kill "$xephyr_pid" 2>/dev/null || true
    fi
}
trap cleanup EXIT

printf '\nInitialising %s\n' "$DPREFIX"
timeout -k 3 30 darling shell uname -a </dev/null
timeout -k 2 10 darling shutdown </dev/null
install -m 0755 "$probe_binary" "$DPREFIX/usr/lib/dyld"
if [[ -n "${DARLING_CACHE_PROBE_OVERLAY_DIR:-}" ]]; then
    printf '\nApplying prefix overlays from %s\n' "$DARLING_CACHE_PROBE_OVERLAY_DIR"
    cp -a "$DARLING_CACHE_PROBE_OVERLAY_DIR/." "$DPREFIX/"
fi
printf '\nControl with the probe dyld and no cache options\n'
timeout -k 3 30 darling shell uname -a </dev/null

enter_calculation() {
    python3 - "$@" <<'PY'
import ctypes as c
import sys
import time

x, y, width, height = map(int, sys.argv[1:])
x11 = c.CDLL("libX11.so.6")
xtst = c.CDLL("libXtst.so.6")
x11.XOpenDisplay.argtypes = [c.c_char_p]
x11.XOpenDisplay.restype = c.c_void_p
x11.XSync.argtypes = [c.c_void_p, c.c_int]
x11.XCloseDisplay.argtypes = [c.c_void_p]
xtst.XTestFakeMotionEvent.argtypes = [c.c_void_p, c.c_int, c.c_int, c.c_int, c.c_ulong]
xtst.XTestFakeButtonEvent.argtypes = [c.c_void_p, c.c_uint, c.c_int, c.c_ulong]
display = x11.XOpenDisplay(None)
if not display:
    raise SystemExit("Could not open the nested X11 display")
try:
    for label, horizontal, vertical in (
        ("2", .37, .78), ("+", .87, .78), ("3", .62, .78), ("=", .87, .93),
    ):
        px, py = x + int(width * horizontal), y + int(height * vertical)
        if not xtst.XTestFakeMotionEvent(display, 0, px, py, 0):
            raise SystemExit("XTest pointer move failed")
        if not xtst.XTestFakeButtonEvent(display, 1, 1, 0):
            raise SystemExit("XTest button press failed")
        if not xtst.XTestFakeButtonEvent(display, 1, 0, 0):
            raise SystemExit("XTest button release failed")
        x11.XSync(display, 0)
        print(f"Clicked {label} at {px},{py}", flush=True)
        time.sleep(.25)
finally:
    x11.XCloseDisplay(display)
PY
}

probe() {
    local label=$1 dir=$2
    shift 2
    local status=0 pid windows window window_info
    local -a geometry
    printf '\n== %s ==\n' "$label"
    timeout -k 3 35 darling shell /usr/bin/env \
        STUB_VERBOSE=1 DYLD_PRINT_LIBRARIES=1 DYLD_PRINT_SEGMENTS=1 \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=$dir" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$selection" "$@" </dev/null &
    pid=$!
    if [[ $1 == "$app" ]]; then
        while kill -0 "$pid" 2>/dev/null; do
            windows=$(xwininfo -root -children | awk '/^[[:space:]]+0x[[:xdigit:]]+/ {print $1}')
            for window in $windows; do
                window_info=$(xwininfo -id "$window" 2>/dev/null || true)
                if grep -q 'Map State: IsViewable' <<<"$window_info" &&
                   awk '/Width:/ {w=$2} /Height:/ {h=$2} END {exit !(w >= 200 && w <= 260 && h >= 300 && h <= 340)}' <<<"$window_info" &&
                   xprop -id "$window" WM_CLASS 2>/dev/null | grep -q '"Calculator"'; then
                    printf 'Mapped Calculator window %s\n%s\n' "$window" "$window_info"
                    sleep 2
                    xwininfo -root -tree
                    xwd -root -out "$logs/intel-cache-calculator-$stamp.xwd"
                    if [[ $test_input == --test-input ]]; then
                        read -r -a geometry <<<"$(awk '
                            /Absolute upper-left X:/ {x=$NF} /Absolute upper-left Y:/ {y=$NF}
                            /Width:/ {w=$NF} /Height:/ {h=$NF}
                            END {print x, y, w, h}' <<<"$window_info")"
                        if enter_calculation "${geometry[@]}"; then
                            sleep 1
                            xwd -root -out "$logs/intel-cache-calculation-$stamp.xwd"
                        fi
                    fi
                    printf 'Stopping Calculator after screenshot capture\n'
                    kill "$pid" 2>/dev/null || true
                    break 2
                fi
            done
            sleep .5
        done
    fi
    wait "$pid" || status=$?
    printf '\nexit=%s\n' "$status"
}

if [[ $test_input != --test-input ]]; then
    probe "Missing cache directory" "$cache_dir/missing" /usr/bin/uname -a
    probe "Cache mapping without using any cached dylib" "$cache_dir" /usr/bin/uname -a
fi

for display in $(seq 2 99); do
    if [[ ! -e /tmp/.X11-unix/X$display && ! -e /tmp/.X$display-lock ]]; then
        break
    fi
done
Xephyr ":$display" -screen 1280x800 -ac -nolisten tcp >"$logs/intel-cache-xephyr-$stamp.log" 2>&1 &
xephyr_pid=$!
for ((attempt=0; attempt<20; ++attempt)); do
    if xdpyinfo -display ":$display" >/dev/null 2>&1; then
        break
    fi
    sleep .25
done
export DISPLAY=:$display
printf '\nXephyr %s on XWayland\n' "$DISPLAY"
xdpyinfo >/dev/null
for ((attempt=1; attempt<=4; ++attempt)); do
    attempt_log=$logs/intel-cache-launch-$stamp-$attempt.log
    printf 'Launch trace %s\n' "$attempt_log"
    probe "$experiment" "$cache_dir" "$app" >"$attempt_log" 2>&1
    cat "$attempt_log"
    if ! grep -q 'could not reserve unoccupied private shared cache region' "$attempt_log"; then
        break
    fi
done
xwininfo -root -tree
printf '\nProbe evidence %s\n' "$log"
