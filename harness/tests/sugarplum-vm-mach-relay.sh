#!/usr/bin/env bash
# Goal 27, step 2: Apple's own SkyLight connects to sugarplum-windowserver through the Mach relay.
# Runs on the VM from ~/sugarplum-work/stage (`just vm-test mach-relay`).
#  - the prefix ~/sugarplum-work/prefix-mach-relay has the `apple-skylight` layer: the base layer without the Rust SkyLight
#    overlay, so `dlopen(.../SkyLight)` gets Big Sur's SkyLight from the shared cache. The runtime settings are those of
#    the Calculator runners (private shared region, the Calculator image list, the crash tracer) plus SkyLight and
#    WatchdogClient (the one dependency of SkyLight that list lacks) in the image list;
#  - a LaunchDaemon plist runs stage/sugarplum-mach-relay with MachServices com.apple.windowserver.active (the names in
#    SERVICE_NAMES of crates/mach-relay/src/relay.rs; add com.apple.windowserver to both if a run shows the client looks it up);
#  - sugarplum-windowserver starts as in the other runners (SUGARPLUM_HARNESS_BACKEND=drm: vt8 under seatd, with the VT
#    restored by sugarplum-vm-vt.sh on every exit path);
#  - stage/skylight-client-probe runs under Darling and prints `PROBE cid=` / `PROBE pid` / `RESULT PASS|FAIL`.
# Checks: the probe passed; the compositor logged a `Mach connection` line with the probe's own cid and pid (the
# `PROBE cid=` and `expected=` values of probe.log); it logged `window released at disconnect` for that same cid and pid
# after the connection line (any other client's disconnect does not count); the stock
# /usr/local/libexec/darling/usr/lib/dyld mtime did not change. The checks are the relay_* functions of
# sugarplum-vm-relay.sh, which harness/tests/test-relay-harness.sh runs offline against doctored logs. harness.log records
# `THERMAL ... host_thermal=` at the start and the end (the Mac's thermal state, see sugarplum-vm-thermal.sh). The
# LaunchDaemon plist is removed from the prefix on every exit path. The compositor socket is in a directory made for this
# run. Prints the sorted list of
# `unhandled routine=` names the compositor logged, which is what to write next. The logs are in
# ~/sugarplum-work/logs/mach-relay-<timestamp>.XXXXXX/: harness.log, probe.log, windowserver.log, mach-relay.log (the relay's own),
# relay-launchd.log (its stderr under launchd), compositor.out. Everything is bounded with `timeout`.
# shellcheck disable=SC2154  # $stage and $logs are read by sugarplum-vm-backend.sh
set -Eeuo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
probe_dir=$stage/dist/experiments/big-sur-cache
windowserver=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
stock=/usr/local/libexec/darling/usr/lib/dyld
logs=$(mktemp -d "$work/logs/mach-relay-$(date +%Y%m%d-%H%M%S).XXXXXX")
run=$(mktemp -d /tmp/sugarplum-mach-relay.XXXXXX)
sock=$run/windowserver.sock
hold_ms=3000
export SUDO_ASKPASS=$stage/vm-askpass.sh
export DPREFIX=$work/prefix-mach-relay
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1

# shellcheck source=harness/tests/sugarplum-vm-backend.sh
source "$stage/sugarplum-vm-backend.sh"
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
# shellcheck source=harness/tests/sugarplum-vm-thermal.sh
source "$stage/sugarplum-vm-thermal.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"

log() { printf '%s harness: %s\n' "$(date +%H:%M:%S.%3N)" "$*"; }
ws_pid=
prior=$(stat -c '%y' "$stock")

cleanup() {
    local rc=$?
    trap - EXIT
    timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
    if [[ -n $ws_pid ]]; then
        kill -TERM "$ws_pid" 2>/dev/null || true
        for _ in 1 2 3 4 5 6; do kill -0 "$ws_pid" 2>/dev/null || break; sleep .5; done
        kill -KILL "$ws_pid" 2>/dev/null || true
    fi
    aqua_backend_restore || rc=1
    relay_remove "$DPREFIX"
    rm -f "$sock"
    rmdir "$run" 2>/dev/null || true
    cp -f "$DPREFIX$relay_errlog" "$logs/relay-launchd.log" 2>/dev/null || true
    local after
    after=$(stat -c '%y' "$stock")
    log "Stock dyld mtime before=$prior after=$after"
    thermal_note end
    [[ $prior == "$after" ]] || rc=1
    if ((rc)); then log "FAILED rc=$rc (logs in $logs)"; fi
    exit "$rc"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

for file in sugarplum-mach-relay skylight-client-probe; do
    [[ -s $stage/$file ]] || { echo "Missing $file. Run it through just vm-test." >&2; exit 1; }
done
[[ -x $windowserver ]] || { echo "Missing $windowserver. Run it through just vm-test." >&2; exit 1; }
thermal_note start
sudo -A -v
aqua_prefix_ensure apple-skylight "$DPREFIX"
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true

# The relay job. The environment points it at the compositor's socket and a log file in this run's directory.
relay_install "$DPREFIX" "$sock" "$logs/mach-relay.log"

# The nested compositor needs KDE's Wayland session (ssh has none of this in its environment).
XDG_RUNTIME_DIR=/run/user/$(id -u)
export XDG_RUNTIME_DIR WAYLAND_DISPLAY=wayland-0 WINIT_UNIX_BACKEND=wayland
unset DISPLAY

# The compositor first: the relay connects to its socket as it starts.
ws=$logs/compositor.out
aqua_backend_enter "$logs/compositor.pid"
SUGARPLUM_WINDOWSERVER_LOG_FILE="$logs/windowserver.log" SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug \
    aqua_backend_exec "$windowserver" --socket "$sock" --width 1280 --height 800 > "$ws" 2>&1 &
ws_pid=$!
echo "$ws_pid" > "$logs/compositor.pid"
for ((i = 0; i < 75; i++)); do
    grep -q "$(aqua_backend_started_pattern)" "$ws" && break
    kill -0 "$ws_pid"
    sleep .2
done
grep -q "$(aqua_backend_started_pattern)" "$ws" || { log 'the compositor did not start'; exit 1; }

# Boot Darling: launchd loads the relay job.
timeout -k 3 40 darling shell uname -a </dev/null > "$logs/setup.log" 2>&1
relay_up=0
if relay_wait "$logs/mach-relay.log"; then relay_up=1; fi
log "relay_up=$relay_up"
((relay_up)) || { log "the relay did not start; see relay-launchd.log"; exit 1; }
aqua_check_binaries "$ws_pid" "$DPREFIX"

# Apple's SkyLight, from the Big Sur cache.
private=/System/Library/PrivateFrameworks
images=$(paste -sd: "$probe_dir/calculator-boundary-selection.txt"):$private/SkyLight.framework/Versions/A/SkyLight:$private/WatchdogClient.framework/Versions/A/WatchdogClient
probe_rc=0
timeout -k 5 150 darling shell /usr/bin/env DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib \
    /usr/local/bin/skylight-client-probe --hold-ms "$hold_ms" </dev/null > "$logs/probe.log" 2>&1 || probe_rc=$?
log "probe exit=$probe_rc"
grep -E '^(PROBE|RESULT)' "$logs/probe.log" || tail -n 20 "$logs/probe.log"

# The server's side of it: this probe's connection, by the cid and pid the probe printed, and the disconnect of that
# same connection.
result=FAIL
fail_why=
grep -q '^RESULT PASS' "$logs/probe.log" && result=PASS || fail_why='probe did not pass'
cid=
expected_pid=
if ids=$(relay_probe_ids "$logs/probe.log"); then read -r cid expected_pid <<< "$ids"; else fail_why+='; the probe printed no cid and pid'; result=FAIL; fi
connection=
if [[ -n $cid ]]; then connection=$(relay_server_connected "$logs/windowserver.log" "$cid" "$expected_pid" || true); fi
if [[ -n $connection ]]; then log "server: $connection"; else result=FAIL; fail_why+="; no Mach connection with cid=${cid:-?} pid=${expected_pid:-?} in the windowserver log"; fi
disconnected=
if [[ -n $connection ]]; then
    for ((i = 0; i < 50; i++)); do
        if disconnected=$(relay_server_disconnected "$logs/windowserver.log" "$cid" "$expected_pid"); then break; fi
        sleep .2
    done
fi
if [[ -n $disconnected ]]; then log "server: $disconnected"; else result=FAIL; fail_why+="; the server did not log the disconnect of cid=${cid:-?} pid=${expected_pid:-?}"; fi
log "unhandled routines the client asked for (sorted):"
grep -o 'unhandled routine=[A-Za-z0-9_]* id=[0-9]*' "$logs/windowserver.log" | sort -u | sed 's/^/    /' || true
log "RESULT $result${fail_why:+ ($fail_why)}"
[[ $result == PASS ]]
