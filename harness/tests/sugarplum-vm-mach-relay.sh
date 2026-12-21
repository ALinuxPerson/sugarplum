#!/usr/bin/env bash
# Goal 27, step 2: Apple's own SkyLight connects to sugarplum-windowserver through the Mach relay.
# Runs on the VM from ~/sugarplum-work/stage (`just vm-stage`, then `just vm-test mach-relay`).
#  - the prefix ~/sugarplum-work/prefix-mach-relay has the `apple-skylight` layer: the base layer without the Rust SkyLight
#    overlay, so `dlopen(.../SkyLight)` gets Big Sur's SkyLight from the shared cache. The runtime settings are those of
#    the Calculator runners (private shared region, the Calculator image list, the crash tracer) plus SkyLight and
#    WatchdogClient (the one dependency of SkyLight that list lacks) in the image list;
#  - a LaunchDaemon plist runs stage/sugarplum-mach-relay with MachServices com.apple.windowserver.active (the names in
#    SERVICE_NAMES of crates/mach-relay/src/relay.rs; add com.apple.windowserver to both if a run shows the client looks it up);
#  - sugarplum-windowserver starts as in the other runners (SUGARPLUM_HARNESS_BACKEND=drm: vt8 under seatd, with the VT
#    restored by sugarplum-vm-vt.sh on every exit path);
#  - stage/skylight-client-probe runs under Darling and prints `PROBE cid=` / `PROBE pid` / `RESULT PASS|FAIL`.
# Checks: the probe passed; the compositor logged a Mach connection with the probe's pid; it logged the disconnect after
# the probe exited; the stock /usr/local/libexec/darling/usr/lib/dyld mtime did not change. Prints the sorted list of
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
sock=/tmp/sugarplum-mach-relay-test.sock
hold_ms=3000
export SUDO_ASKPASS=$stage/vm-askpass.sh
export DPREFIX=$work/prefix-mach-relay
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1

# shellcheck source=harness/tests/sugarplum-vm-backend.sh
source "$stage/sugarplum-vm-backend.sh"
# shellcheck source=harness/tests/sugarplum-vm-prefix.sh
source "$stage/sugarplum-vm-prefix.sh"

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
    rm -f "$sock"
    cp -f "$DPREFIX/var/log/sugarplum-mach-relay.stderr" "$logs/relay-launchd.log" 2>/dev/null || true
    local after
    after=$(stat -c '%y' "$stock")
    log "Stock dyld mtime before=$prior after=$after"
    [[ $prior == "$after" ]] || rc=1
    if ((rc)); then log "FAILED rc=$rc (logs in $logs)"; fi
    exit "$rc"
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

for file in sugarplum-mach-relay skylight-client-probe; do
    [[ -s $stage/$file ]] || { echo "Missing $file. Run overlays/build-compat-overlays.sh and just vm-stage." >&2; exit 1; }
done
[[ -x $windowserver ]] || { echo "Missing $windowserver. Run just deploy." >&2; exit 1; }
sudo -A -v
aqua_prefix_ensure apple-skylight "$DPREFIX"
timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true

# The relay job. The environment points it at the compositor's socket and a log file in this run's directory.
relay=/usr/local/libexec/sugarplum-mach-relay
errlog=/var/log/sugarplum-mach-relay.stderr
mkdir -p "$DPREFIX/usr/local/libexec" "$DPREFIX/usr/local/bin" "$DPREFIX/System/Library/LaunchDaemons" "$DPREFIX/var/log"
install -m 0755 "$stage/sugarplum-mach-relay" "$DPREFIX$relay"
install -m 0755 "$stage/skylight-client-probe" "$DPREFIX/usr/local/bin/skylight-client-probe"
rm -f "$DPREFIX$errlog" "$logs/mach-relay.log"
python3 -I - "$DPREFIX/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist" "$relay" "$errlog" \
    "/Volumes/SystemRoot$sock" "/Volumes/SystemRoot$logs/mach-relay.log" <<'PY'
import plistlib, sys
target, relay, errlog, sock, log = sys.argv[1:]
job = {
    "Label": "org.sugarplum.mach-relay",
    "ProgramArguments": [relay],
    "RunAtLoad": True,
    "KeepAlive": False,
    "StandardOutPath": errlog,
    "StandardErrorPath": errlog,
    "EnvironmentVariables": {
        "SUGARPLUM_MACH_RELAY_SOCKET": sock,
        "SUGARPLUM_MACH_RELAY_LOG_FILE": log,
        "SUGARPLUM_LOG": "info,sugarplum_mach_relay=debug",
    },
    "MachServices": {"com.apple.windowserver.active": True},
}
with open(target, "wb") as f:
    plistlib.dump(job, f)
PY
chmod 644 "$DPREFIX/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist"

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
for ((i = 0; i < 100; i++)); do
    if grep -q 'serving a service port' "$logs/mach-relay.log" 2>/dev/null; then relay_up=1; break; fi
    sleep .3
done
log "relay_up=$relay_up"
((relay_up)) || { log "the relay did not start; see relay-launchd.log"; exit 1; }

# Apple's SkyLight, from the Big Sur cache.
private=/System/Library/PrivateFrameworks
images=$(paste -sd: "$probe_dir/calculator-boundary-selection.txt"):$private/SkyLight.framework/Versions/A/SkyLight:$private/WatchdogClient.framework/Versions/A/WatchdogClient
ws_lines=$(wc -l < "$logs/windowserver.log")
probe_rc=0
timeout -k 5 150 darling shell /usr/bin/env DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
    "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
    DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib \
    /usr/local/bin/skylight-client-probe --hold-ms "$hold_ms" </dev/null > "$logs/probe.log" 2>&1 || probe_rc=$?
log "probe exit=$probe_rc"
grep -E '^(PROBE|RESULT)' "$logs/probe.log" || tail -n 20 "$logs/probe.log"

# The server's side of it.
expected_pid=$(sed -n 's/^PROBE pid rc=.* expected=\([0-9]*\).*/\1/p' "$logs/probe.log" | head -1)
result=FAIL
fail_why=
grep -q '^RESULT PASS' "$logs/probe.log" && result=PASS || fail_why='probe did not pass'
connection=
if [[ -n $expected_pid ]]; then
    connection=$(tail -n "+$((ws_lines + 1))" "$logs/windowserver.log" | grep -E "Mach connection.*pid=$expected_pid( |$)" | head -1 || true)
fi
if [[ -n $connection ]]; then log "server: $connection"; else result=FAIL; fail_why+="; no Mach connection for the probe's pid in the windowserver log"; fi
disconnected=0
for ((i = 0; i < 50; i++)); do
    if tail -n "+$((ws_lines + 1))" "$logs/windowserver.log" | grep -q 'client disconnected'; then disconnected=1; break; fi
    sleep .2
done
((disconnected)) || { result=FAIL; fail_why+='; the server did not log the disconnect'; }
log "unhandled routines the client asked for (sorted):"
grep -o 'unhandled routine=[A-Za-z0-9_]* id=[0-9]*' "$logs/windowserver.log" | sort -u | sed 's/^/    /' || true
log "RESULT $result${fail_why:+ ($fail_why)}"
[[ $result == PASS ]]
