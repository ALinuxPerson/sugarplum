#!/usr/bin/env bash
# VM side: launch an app into the running aqua4darling SDDM session (aqua4darling-session.sh). Usage:
#   aqua-vm-session-app.sh calculator
# Uses the session socket $work/session/windowserver.sock and writes app.log/skylight.log into the session log
# directory $work/session/current/<app>/. Boots the prefix selected by A4D_HARNESS_LSD, copies the
# staged SystemVersion.plist, starts the app detached, waits (bounded, host-thermal-aware like the native runner)
# for its full window and prints machine-readable lines:
#   APP=calculator HOST_PID=<timeout pid> PID=<darwin pid> WID=<window id> POS=<x,y> ELAPSED_US=<n>
# Exits 1 when no session windowserver is live or the window never appears. Overlays are not reinstalled.
# The launch environment is duplicated from aqua-vm-apps.sh launch(). Add Finder/Dock cases to app_config.
# Run from ~/aqua4darling-work/stage on the VM.
set -Eeuo pipefail
umask 077
work=$HOME/aqua4darling-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
session=$work/session
sock=$session/windowserver.sock
event_path=${A4D_SKYLIGHT_EVENT_PATH:-native}
app=${1:-}

die() { echo "aqua-vm-session-app: $*" >&2; exit 1; }
[[ -n $app ]] || die 'usage: aqua-vm-session-app.sh calculator'
pid=$(cat "$session/windowserver.pid" 2>/dev/null || true)
if [[ -z $pid ]] || ! kill -0 "$pid" 2>/dev/null; then die "no live session windowserver (pid file $session/windowserver.pid)"; fi
[[ -S $sock ]] || die "no session socket $sock"
logdir=$(readlink -f "$session/current") || die 'no session/current'
ws=$logdir/wayland.log
[[ -f $ws ]] || die "missing $ws"

case ${A4D_HARNESS_LSD:-apple} in
    apple)
        [[ ! -e $logdir/rust-lsd ]] || die 'Rust session already selected'
        export DPREFIX=$work/prefix-apple-session A4D_SKYLIGHT_APPLE_LSD=1
        bash "$stage/aqua-vm-apple-lsd.sh" session ;;
    rust)
        [[ ! -e $logdir/apple-lsd ]] || die 'Apple session already selected'
        export DPREFIX=$work/prefix-calculator-vm A4D_SKYLIGHT_APPLE_LSD=0 ;;
    *) die 'Expected A4D_HARNESS_LSD=apple or rust' ;;
esac
touch "$logdir/${A4D_HARNESS_LSD:-apple}-lsd"
echo "DPREFIX=$DPREFIX A4D_SKYLIGHT_APPLE_LSD=$A4D_SKYLIGHT_APPLE_LSD"

core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:$(paste -sd: "$probe/calculator-boundary-selection.txt")
executable='' images='' frame=''
app_config() {
    case $app in
        calculator)
            executable=$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator
            images=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
            frame='OP_FLUSH.*size=232x321' ;;
        *) die "unknown app '$app' (supported: calculator)" ;;
    esac
}
app_config
attempt_dir=$logdir/$app
mkdir -p "$attempt_dir"
setup=$attempt_dir/setup.log
echo "session logs: $logdir"
timeout -k 2 10 darling shutdown </dev/null > "$setup" 2>&1 || true
{
    timeout -k 3 25 darling shell uname -a </dev/null
    timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays/System/Library/CoreServices/SystemVersion.plist" /System/Library/CoreServices/SystemVersion.plist </dev/null
    timeout -k 2 10 darling shell sw_vers </dev/null
} >> "$setup" 2>&1
# The shutdown above does not touch the compositor: it only knew the previous apps.
kill -0 "$pid" 2>/dev/null || die 'session windowserver exited during prefix boot'

first_line=$(( $(wc -l < "$ws") + 1 ))
setsid timeout -k 3 300 darling shell /usr/bin/env \
    "A4D_SKYLIGHT_APPLE_LSD=$A4D_SKYLIGHT_APPLE_LSD" STUB_VERBOSE=1 A4D_SKYLIGHT_STUB_VERBOSE=1 A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 DYLD_PRINT_LIBRARIES=1 "A4D_SKYLIGHT_EVENT_PATH=$event_path" \
    "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
    "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$attempt_dir/skylight.log" \
    DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib \
    "/Volumes/SystemRoot$executable" -NSWindowHostsLayersInWindowServer NO </dev/null > "$attempt_dir/app.log" 2>&1 &
host_pid=$!
echo "START $app host_pid=$host_pid"

# shellcheck source=harness/aqua-vm-readiness.sh
source "$stage/aqua-vm-readiness.sh"
app_name=${executable##*/}
deadline=0
startup_budget "$app" 1
started=$EPOCHREALTIME
next_sample=1000000
while :; do
    elapsed=$(( ${EPOCHREALTIME/./} - ${started/./} ))
    if owner=$(ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"); then
        read -r app_pid app_wid <<< "$owner"
        pos=$(sed -nE "s/.*OP_FLUSH pid=$app_pid wid=$app_wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1,\\2/p" "$ws" | tail -1)
        echo "READY $app pid/wid=$owner elapsed_us=$elapsed"
        echo "APP=$app HOST_PID=$host_pid PID=$app_pid WID=$app_wid POS=$pos ELAPSED_US=$elapsed"
        exit 0
    fi
    kill -0 "$host_pid" 2>/dev/null || { echo "FAILED $app: process exited"; tail -n 20 "$attempt_dir/app.log" || true; exit 1; }
    kill -0 "$pid" 2>/dev/null || { echo "FAILED $app: session windowserver exited"; exit 1; }
    if ((elapsed >= next_sample)); then
        startup_budget "$app" 1
        next_sample=$((elapsed + 1000000))
    fi
    if ((elapsed >= deadline * 1000000)); then
        echo "FAILED $app: no window within ${deadline}s"
        kill -TERM "$host_pid" 2>/dev/null || true
        exit 1
    fi
    sleep .25
done
