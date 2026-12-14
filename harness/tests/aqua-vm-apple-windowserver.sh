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
# shellcheck disable=SC2329 # Called by the EXIT trap.
cleanup() {
    local status=$1 after
    timeout -k 2 10 darling shutdown </dev/null >>"$out/shutdown.log" 2>&1 || true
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
timeout -k 3 25 darling shell uname -a </dev/null >"$out/startup.log" 2>&1
sample_server() {
    local pid
    local -x SUDO_ASKPASS=$stage/vm-askpass.sh
    pid=$(ps -eo pid=,comm=,args= | awk -v exe="$binary" '$2=="mldr" && $3==exe {print $1}')
    if [[ $pid =~ ^[0-9]+$ ]]; then
        timeout -k 2 4 sudo -A cat "/proc/$pid/maps" >"$out/maps.log" 2>&1 || true
        timeout -k 2 10 sudo -A gdb -q -nx -batch -iex 'set debuginfod enabled off' \
            -p "$pid" -x "$stage/aqua-vm-lock-sample.gdb" >"$out/stack.log" 2>&1 || true
    else
        echo "No unique WindowServer PID" >>"$out/harness.log"
    fi
}
for attempt in {1..4}; do
    log=$out/server-$attempt.log
    rc=0
    # Drain excess output without letting a tight retry loop fill the VM.
    exec {log_fd}> >(timeout -k 1 35 bash -c 'stdbuf -o0 head -c 8388608; cat >/dev/null' >"$log")
    logger=$!
    timeout -k 3 30 darling shell /usr/bin/env DYLD_PRINT_LIBRARIES=1 STUB_VERBOSE=1 \
        "A4D_HARNESS_WS_SKIP_HID_OPEN=${A4D_HARNESS_WS_SKIP_HID_OPEN:-0}" \
        "A4D_HARNESS_WS_LIMIT_GPU_WAIT=${A4D_HARNESS_WS_LIMIT_GPU_WAIT:-0}" \
        "A4D_HARNESS_WS_FAKE_WRANGLER=${A4D_HARNESS_WS_FAKE_WRANGLER:-0}" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$selection" OBJC_DISABLE_PREOPTIMIZATION=YES \
        DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/windowserver-trace.dylib \
        "$binary" -daemon "$@" </dev/null >&"$log_fd" 2>&1 &
    launch=$!
    exec {log_fd}>&-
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
    grep -q 'could not reserve' "$log" || break
done
exit "$rc"
