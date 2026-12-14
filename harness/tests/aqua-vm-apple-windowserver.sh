#!/usr/bin/env bash
# VM only. Probe Apple's WindowServer in a disposable copy of the idle Calculator prefix.
set -euo pipefail
work=$HOME/aqua4darling-work
stage=$work/stage
stock=/usr/local/libexec/darling/usr/lib/dyld
before=$(stat -c %y "$stock")
sky=/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
binary=$sky/Resources/WindowServer
selection=$sky/SkyLight:/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit:/System/Library/PrivateFrameworks/RemoteViewServices.framework/Versions/A/RemoteViewServices:$(grep -vxF /usr/lib/libsandbox.1.dylib "$stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt" | paste -sd: -)
out=$(mktemp -d "$work/logs/apple-windowserver-XXXXXX")
echo "$out"
DPREFIX=$(mktemp -d "$work/prefix-windowserver.XXXXXX")
export DPREFIX
client_probe=${A4D_HARNESS_WS_CLIENT_PROBE:-0}
launchd_mode=${A4D_HARNESS_WS_LAUNCHD:-0}
log_oslog=${A4D_HARNESS_WS_LOG_OSLOG:-0}
allow_session=${A4D_HARNESS_WS_ALLOW_SESSION:-0}
create_session=${A4D_HARNESS_WS_CREATE_SESSION:-0}
strip_tg_tracking=${A4D_HARNESS_WS_STRIP_TG_TRACKING:-0}
fake_iosurface=${A4D_HARNESS_WS_FAKE_IOSURFACE:-0}
fix_mk_timer=${A4D_HARNESS_WS_FIX_MK_TIMER:-0}
dump_iosurface=${A4D_HARNESS_WS_DUMP_IOSURFACE:-0}
dump_iosurface_dir=
errlog=/var/log/apple-windowserver.stderr
# shellcheck disable=SC2329 # Called by the EXIT trap.
cleanup() {
    local status=$1 after
    timeout -k 2 10 darling shutdown </dev/null >>"$out/shutdown.log" 2>&1 || true
    if [[ $launchd_mode == 1 && -f $DPREFIX$errlog ]]; then
        head -c 8388608 "$DPREFIX$errlog" >"$out/server-launchd.log" 2>/dev/null || true
    fi
    if [[ $dump_iosurface == 1 && -d $DPREFIX/var/log/WindowServerDump ]]; then
        cp -a "$DPREFIX/var/log/WindowServerDump/"*.ppm "$out/" 2>/dev/null || true
    fi
    after=$(stat -c %y "$stock")
    echo "stock dyld before=$before after=$after" | tee -a "$out/harness.log"
    [[ $before == "$after" ]] || status=1
    if ! mountpoint -q "$DPREFIX"; then
        rm -rf -- "$DPREFIX"
    fi
    exit "$status"
}
trap 'cleanup "$?"' EXIT
cp -a --reflink=auto "$work/prefix-calculator-vm/." "$DPREFIX/"
rm -f "$DPREFIX$sky/SkyLight"
install -m755 "$stage/windowserver-trace.dylib" "$DPREFIX/usr/lib/"
install -Dm755 "$stage/WindowServer" "$DPREFIX$binary"
if [[ $dump_iosurface == 1 ]]; then
    dump_iosurface_dir=/var/log/WindowServerDump
    mkdir -p "$DPREFIX$dump_iosurface_dir"
    chmod 1777 "$DPREFIX$dump_iosurface_dir"
fi
server_timeout=30
drain_timeout=35
if [[ $client_probe == 1 ]]; then
    install -Dm755 "$stage/windowserver-client-probe" "$DPREFIX/usr/local/bin/windowserver-client-probe"
    server_timeout=45
    drain_timeout=50
fi
if [[ $launchd_mode == 1 ]]; then
    wrapper=/usr/local/libexec/apple-windowserver.sh
    plist=$DPREFIX/System/Library/LaunchDaemons/com.apple.WindowServer.plist
    mkdir -p "$DPREFIX/usr/local/libexec" "$DPREFIX/System/Library/LaunchDaemons" "$DPREFIX/var/log" \
        "$DPREFIX/private/tmp/WindowServerHome" "$DPREFIX/private/tmp/WindowServerCache"
    chmod 1777 "$DPREFIX/private/tmp/WindowServerHome" "$DPREFIX/private/tmp/WindowServerCache"
    {
        printf '%s\n' '#!/usr/bin/env bash'
        printf 'export HOME=/private/tmp/WindowServerHome\n'
        printf 'export DYLD_PRINT_LIBRARIES=1\n'
        printf 'export STUB_VERBOSE=1\n'
        printf 'export A4D_HARNESS_WS_SKIP_HID_OPEN=%q\n' "${A4D_HARNESS_WS_SKIP_HID_OPEN:-0}"
        printf 'export A4D_HARNESS_WS_LIMIT_GPU_WAIT=%q\n' "${A4D_HARNESS_WS_LIMIT_GPU_WAIT:-0}"
        printf 'export A4D_HARNESS_WS_FAKE_WRANGLER=%q\n' "${A4D_HARNESS_WS_FAKE_WRANGLER:-0}"
        printf 'export A4D_HARNESS_WS_LOG_OSLOG=%q\n' "$log_oslog"
        printf 'export A4D_HARNESS_WS_ALLOW_SESSION=%q\n' "$allow_session"
        printf 'export A4D_HARNESS_WS_STRIP_TG_TRACKING=%q\n' "$strip_tg_tracking"
        printf 'export A4D_HARNESS_WS_FAKE_IOSURFACE=%q\n' "$fake_iosurface"
        printf 'export A4D_HARNESS_WS_FIX_MK_TIMER=%q\n' "$fix_mk_timer"
        printf 'export A4D_HARNESS_WS_DUMP_IOSURFACE_DIR=%q\n' "$dump_iosurface_dir"
        printf 'export DYLD_SHARED_REGION=private\n'
        printf 'export DYLD_SHARED_CACHE_DIR=%q\n' "/Volumes/SystemRoot$work/media/dyld"
        printf 'export DARLING_DYLD_CACHE_PROBE_IMAGE=%q\n' "$selection"
        printf 'export OBJC_DISABLE_PREOPTIMIZATION=YES\n'
        printf 'export DYLD_INSERT_LIBRARIES=/usr/lib/windowserver-trace.dylib:/usr/lib/libdarling_crash_trace.dylib\n'
        printf 'exec %q -daemon' "$binary"
        if [[ $# -gt 0 ]]; then
            printf ' %q' "$@"
        fi
        printf '\n'
    } >"$DPREFIX$wrapper"
    chmod 755 "$DPREFIX$wrapper"
    python3 -I - "$plist" "$wrapper" "$errlog" <<'PY'
import plistlib, sys
target, wrapper, errlog = sys.argv[1:]
job = {
    "Label": "com.apple.WindowServer",
    "ProgramArguments": ["/bin/bash", wrapper],
    "RunAtLoad": True,
    "KeepAlive": False,
    "StandardOutPath": errlog,
    "StandardErrorPath": errlog,
    "MachServices": {
        "com.apple.windowserver": True,
        "com.apple.windowserver.active": True,
        "com.apple.VirtualDisplay": True,
        "com.apple.CoreDisplay.master": True,
        "com.apple.CoreDisplay.Notification": True,
        "com.apple.CARenderServer": True,
    },
}
with open(target, "wb") as f:
    plistlib.dump(job, f)
PY
    chmod 644 "$plist"
fi
timeout -k 3 25 darling shell uname -a </dev/null >"$out/startup.log" 2>&1
sample_pid() {
    local exe=$1 maps_out=$2 stack_out=$3 missing_msg=$4 pid
    local -x SUDO_ASKPASS=$stage/vm-askpass.sh
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
    if [[ $pid =~ ^[0-9]+$ ]]; then
        timeout -k 2 4 sudo -A cat "/proc/$pid/maps" >"$maps_out" 2>&1 || true
        timeout -k 2 10 sudo -A gdb -q -nx -batch -iex 'set debuginfod enabled off' \
            -p "$pid" -x "$stage/aqua-vm-lock-sample.gdb" >"$stack_out" 2>&1 || true
    else
        echo "$missing_msg" >>"$out/harness.log"
    fi
}
sample_server() {
    sample_pid "$binary" "$out/maps.log" "$out/stack.log" "No unique WindowServer PID"
}
sample_client() {
    sample_pid "/usr/local/bin/windowserver-client-probe" "$out/client-maps.log" "$out/client-stack.log" "No unique client probe PID"
}
run_client_probe() {
    local attempt=$1 cattempt clog client_launch
    client_rc=0
    for cattempt in {1..4}; do
        clog=$out/client-$attempt-$cattempt.log
        client_rc=0
        timeout -k 3 20 darling shell /usr/bin/env STUB_VERBOSE=1 \
            A4D_HARNESS_WS_SKIP_HID_OPEN=0 \
            A4D_HARNESS_WS_LIMIT_GPU_WAIT=0 \
            A4D_HARNESS_WS_FAKE_WRANGLER=0 \
            A4D_HARNESS_WS_ALLOW_SESSION=0 \
            A4D_HARNESS_WS_STRIP_TG_TRACKING=0 \
            A4D_HARNESS_WS_FAKE_IOSURFACE=0 \
            A4D_HARNESS_WS_FIX_MK_TIMER=0 \
            A4D_HARNESS_WS_DUMP_IOSURFACE_DIR= \
            "A4D_HARNESS_WS_LOG_OSLOG=$log_oslog" \
            "A4D_HARNESS_WS_CREATE_SESSION=$create_session" \
            DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
            "DARLING_DYLD_CACHE_PROBE_IMAGE=$selection" OBJC_DISABLE_PREOPTIMIZATION=YES \
            DYLD_INSERT_LIBRARIES=/usr/lib/windowserver-trace.dylib:/usr/lib/libdarling_crash_trace.dylib \
            /usr/local/bin/windowserver-client-probe "/Volumes/SystemRoot$out" </dev/null >"$clog" 2>&1 &
        client_launch=$!
        for _ in {1..48}; do
            kill -0 "$client_launch" 2>/dev/null || break
            sleep 0.25
        done
        if kill -0 "$client_launch" 2>/dev/null; then
            sample_server
            sample_client
        fi
        wait "$client_launch" || client_rc=$?
        echo "client_attempt=$cattempt client_exit=$client_rc" | tee -a "$out/harness.log"
        grep -q 'could not reserve' "$clog" || break
    done
}
if [[ $launchd_mode == 1 ]]; then
    ready=0
    rc=0
    for attempt in {1..3}; do
        for _ in {1..80}; do
            if grep -q 'bootstrap_check_in com.apple.windowserver.active rc=0' "$DPREFIX$errlog" 2>/dev/null; then
                ready=1
                break
            fi
            sleep 0.25
        done
        [[ $ready -eq 1 ]] && break
        ws_pid=$(ps -eo pid=,comm=,args= | awk -v exe="$binary" '$2=="mldr" && $3==exe {print $1}')
        if [[ -z $ws_pid ]] && grep -q 'could not reserve' "$DPREFIX$errlog" 2>/dev/null && [[ $attempt -lt 3 ]]; then
            cp "$DPREFIX$errlog" "$out/server-launchd-attempt-$attempt.log" 2>/dev/null || true
            : >"$DPREFIX$errlog"
            timeout -k 2 10 darling shell launchctl start com.apple.WindowServer </dev/null >>"$out/launchctl.log" 2>&1 || true
            continue
        fi
        break
    done
    if [[ -f $DPREFIX$errlog ]]; then
        head -c 8388608 "$DPREFIX$errlog" >"$out/server-launchd.log" 2>/dev/null || true
    fi
    echo "launchd_ready=$ready" | tee -a "$out/harness.log"
    if [[ $ready -eq 1 ]]; then
        if [[ $client_probe == 1 ]]; then
            sleep 1
            run_client_probe 1
            if [[ ! -s $out/stack.log ]]; then
                sample_server
            fi
            rc=$client_rc
        else
            sleep 5
            sample_server
            rc=0
        fi
    else
        sample_server
        rc=1
    fi
    if [[ -f $DPREFIX$errlog ]]; then
        head -c 8388608 "$DPREFIX$errlog" >"$out/server-launchd.log" 2>/dev/null || true
    fi
    exit "$rc"
fi
for attempt in {1..4}; do
    log=$out/server-$attempt.log
    rc=0
    # Drain excess output without letting a tight retry loop fill the VM.
    exec {log_fd}> >(timeout -k 1 "$drain_timeout" bash -c 'stdbuf -o0 head -c 8388608; cat >/dev/null' >"$log")
    logger=$!
    timeout -k 3 "$server_timeout" darling shell /usr/bin/env DYLD_PRINT_LIBRARIES=1 STUB_VERBOSE=1 \
        "A4D_HARNESS_WS_SKIP_HID_OPEN=${A4D_HARNESS_WS_SKIP_HID_OPEN:-0}" \
        "A4D_HARNESS_WS_LIMIT_GPU_WAIT=${A4D_HARNESS_WS_LIMIT_GPU_WAIT:-0}" \
        "A4D_HARNESS_WS_FAKE_WRANGLER=${A4D_HARNESS_WS_FAKE_WRANGLER:-0}" \
        "A4D_HARNESS_WS_LOG_OSLOG=$log_oslog" \
        "A4D_HARNESS_WS_ALLOW_SESSION=$allow_session" \
        "A4D_HARNESS_WS_STRIP_TG_TRACKING=$strip_tg_tracking" \
        "A4D_HARNESS_WS_FAKE_IOSURFACE=$fake_iosurface" \
        "A4D_HARNESS_WS_FIX_MK_TIMER=$fix_mk_timer" \
        "A4D_HARNESS_WS_DUMP_IOSURFACE_DIR=$dump_iosurface_dir" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$selection" OBJC_DISABLE_PREOPTIMIZATION=YES \
        DYLD_INSERT_LIBRARIES=/usr/lib/windowserver-trace.dylib:/usr/lib/libdarling_crash_trace.dylib \
        "$binary" -daemon "$@" </dev/null >&"$log_fd" 2>&1 &
    launch=$!
    exec {log_fd}>&-
    if [[ $client_probe == 1 ]]; then
        ready=0
        for _ in {1..60}; do
            if grep -q 'bootstrap_check_in com.apple.windowserver.active rc=0' "$log" 2>/dev/null; then
                ready=1
                break
            fi
            kill -0 "$launch" 2>/dev/null || break
            sleep 0.25
        done
        if [[ $ready -eq 1 ]] && kill -0 "$launch" 2>/dev/null; then
            sleep 1
            run_client_probe "$attempt"
            if kill -0 "$launch" 2>/dev/null; then
                if [[ ! -s $out/stack.log ]]; then
                    sample_server
                fi
                kill -TERM "$launch" 2>/dev/null || true
                wait "$launch" || true
                wait "$logger" || true
                echo "server stopped after client probe" | tee -a "$out/harness.log"
                rc=$client_rc
            else
                wait "$launch" || rc=$?
                wait "$logger" || true
                echo "attempt=$attempt exit=$rc" | tee -a "$out/harness.log"
                [[ $rc -eq 0 && $client_rc -ne 0 ]] && rc=$client_rc
            fi
        else
            if kill -0 "$launch" 2>/dev/null; then
                sample_server
            fi
            wait "$launch" || rc=$?
            wait "$logger" || true
            echo "attempt=$attempt exit=$rc" | tee -a "$out/harness.log"
        fi
    else
        for _ in {1..40}; do
            kill -0 "$launch" 2>/dev/null || break
            sleep 0.25
        done
        if kill -0 "$launch" 2>/dev/null; then
            sample_server
        fi
        wait "$launch" || rc=$?
        wait "$logger" || true
        echo "attempt=$attempt exit=$rc" | tee -a "$out/harness.log"
    fi
    grep -q 'could not reserve' "$log" || break
done
exit "$rc"
