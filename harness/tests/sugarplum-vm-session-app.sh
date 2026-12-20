#!/usr/bin/env bash
# VM side: launch an app into the running sugarplum SDDM session (sugarplum-session.sh). Usage:
#   sugarplum-vm-session-app.sh calculator
# Uses the session socket $work/session/windowserver.sock and writes app.log/skylight.log into the session log
# directory $work/session/current/<app>/. Uses the running desktop prefix,
# starts the app detached, waits (bounded, host-thermal-aware like the native runner)
# for its full window and prints machine-readable lines:
#   APP=calculator HOST_PID=<timeout pid> PID=<darwin pid> WID=<window id> POS=<x,y> ELAPSED_US=<n>
# Exits 1 when no session windowserver is live or the window never appears. Overlays are not reinstalled.
# The launch environment is duplicated from sugarplum-vm-apps.sh launch().
# Run from ~/sugarplum-work/stage on the VM.
# shellcheck disable=SC2154 # os_log_env comes from sugarplum-vm-os-log.sh
set -Eeuo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
probe=$stage/dist/experiments/big-sur-cache
media=$stage/media/20G1443
session=$work/session
sock=$session/windowserver.sock
# shellcheck source=sugarplum-vm-os-log.sh
source "$stage/sugarplum-vm-os-log.sh"
app=${1:-}

die() { echo "sugarplum-vm-session-app: $*" >&2; exit 1; }
[[ -n $app ]] || die 'usage: sugarplum-vm-session-app.sh calculator'
pid=$(cat "$session/windowserver.pid" 2>/dev/null || true)
if [[ -z $pid ]] || ! kill -0 "$pid" 2>/dev/null; then die "no live session windowserver (pid file $session/windowserver.pid)"; fi
[[ -S $sock ]] || die "no session socket $sock"
logdir=$(readlink -f "$session/current") || die 'no session/current'
ws=$logdir/wayland.log
[[ -f $ws ]] || die "missing $ws"

export DPREFIX=$work/prefix-apple-desktop
for ((i=0; i<180; i++)); do
    if grep -q 'window flushed .*size=260x284' "$ws" && grep -q 'window level set .*level=20' "$ws"; then break; fi
    kill -0 "$pid" 2>/dev/null || die 'compositor stopped'
    sleep .25
done
((i < 180)) || die "desktop not ready"
echo "DPREFIX=$DPREFIX"

core=/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices
selection=$core:$(paste -sd: "$probe/calculator-boundary-selection.txt")
executable='' images='' frame=''
app_config() {
    case $app in
        calculator)
            executable=$media/root/System/Applications/Calculator.app/Contents/MacOS/Calculator
            images=/System/Library/PrivateFrameworks/Calculate.framework/Versions/A/Calculate:/System/Library/PrivateFrameworks/OAuth.framework/Versions/A/OAuth:$selection
            frame='window flushed.*size=232x321' ;;
        *) die "unknown app '$app' (supported: calculator)" ;;
    esac
}
app_config
attempt_dir=$logdir/$app
mkdir -p "$attempt_dir"
first_line=$(( $(wc -l < "$ws") + 1 ))
setsid timeout -k 3 300 darling shell /usr/bin/env \
    STUB_VERBOSE=1 SUGARPLUM_LOG=info,sugarplum_skylight_ffi::stubs=debug DYLD_PRINT_LIBRARIES=1 "${os_log_env[@]}" \
    "SUGARPLUM_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
    "SUGARPLUM_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$attempt_dir/skylight.log" \
    DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib \
    "/Volumes/SystemRoot$executable" -NSWindowHostsLayersInWindowServer NO </dev/null > "$attempt_dir/app.log" 2>&1 &
host_pid=$!
echo "START $app host_pid=$host_pid"

# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
app_name=${executable##*/}
deadline=0
startup_budget "$app" 1
started=$EPOCHREALTIME
next_sample=1000000
while :; do
    elapsed=$(( ${EPOCHREALTIME/./} - ${started/./} ))
    if owner=$(ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"); then
        read -r app_pid app_wid <<< "$owner"
        pos=$(sed -nE "s/.*window flushed pid=$app_pid wid=$app_wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1,\\2/p" "$ws" | tail -1)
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
