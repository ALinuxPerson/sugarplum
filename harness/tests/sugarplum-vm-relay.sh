#!/usr/bin/env bash
# Shared by the Mach relay runners (sugarplum-vm-mach-relay.sh, and the calculator-apple-skylight mode of
# sugarplum-vm-native-events.sh): install the relay as a LaunchDaemon in a prefix and wait until it serves.
# relay_install PREFIX SOCKET LOGFILE   installs stage/sugarplum-mach-relay (and the client probe when staged) and the
#                                       job plist; SOCKET and LOGFILE are host paths (the job sees them under /Volumes/SystemRoot)
# relay_wait LOGFILE [TRIES]            waits for the relay's `serving a service port` line (0.3 s per try)
# relay_errlog                          the job's stderr path inside the prefix
# The caller supplies $stage. Boot Darling (any `darling shell`) after the compositor is up: launchd loads the job then.
# shellcheck disable=SC2154
relay_errlog=/var/log/sugarplum-mach-relay.stderr

relay_install() {
    local prefix=$1 sock=$2 log=$3 relay=/usr/local/libexec/sugarplum-mach-relay
    mkdir -p "$prefix/usr/local/libexec" "$prefix/usr/local/bin" "$prefix/System/Library/LaunchDaemons" "$prefix/var/log"
    install -m 0755 "$stage/sugarplum-mach-relay" "$prefix$relay"
    if [[ -s $stage/skylight-client-probe ]]; then install -m 0755 "$stage/skylight-client-probe" "$prefix/usr/local/bin/skylight-client-probe"; fi
    rm -f "$prefix$relay_errlog" "$log"
    python3 -I - "$prefix/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist" "$relay" "$relay_errlog" \
        "/Volumes/SystemRoot$sock" "/Volumes/SystemRoot$log" <<'PY'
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
    chmod 644 "$prefix/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist"
}

relay_wait() {
    local log=$1 tries=${2:-100} i
    for ((i = 0; i < tries; i++)); do
        if grep -q 'serving a service port' "$log" 2>/dev/null; then return 0; fi
        sleep .3
    done
    return 1
}
