#!/usr/bin/env bash
# Shared by the Mach relay runners (sugarplum-vm-mach-relay.sh, sugarplum-vm-native-events.sh, sugarplum-vm-finder.sh, sugarplum-vm-desktop.sh and, in dock-launch, sugarplum-vm-dock.sh): install the relay as a LaunchDaemon in a prefix and wait until it serves.
# relay_install PREFIX SOCKET LOGFILE [IMAGES]  installs stage/sugarplum-mach-relay (and the client probe when staged) and the
#                                       job plist; SOCKET and LOGFILE are host paths (the job sees them under /Volumes/SystemRoot).
#                                       With IMAGES (colon-separated) the relay gets those from the Big Sur cache in $work, as
#                                       the apps do: it loads LaunchServices to report the front app, which must be the one
#                                       that talks to Apple's launchservicesd. Without IMAGES it would load Darling's own
# relay_wait LOGFILE [TRIES]            waits for the relay's `serving a service port` line (0.3 s per try)
# relay_remove PREFIX                   removes the job plist again; every runner that installed it calls it on every exit path
#                                       (an EXIT trap; the launcher for the desktop session), so no later boot of the prefix loads
#                                       a job that points at a dead socket
# relay_uninstall PREFIX                relay_remove, and the binaries and wrapper too: for a prefix that runs without the relay use
#                                       as well (Dock's), where aqua_check_binaries would refuse a copy left from an older build
# relay_probe_ids PROBE_LOG             prints `CID PID` from the client probe's `PROBE cid=` and `PROBE pid ... expected=` lines
# relay_server_connected WSLOG CID PID  prints the server's `Mach connection` line that names both this cid and this pid
# relay_server_disconnected WSLOG CID PID  prints the server's `window released at disconnect` line (logged when any
#                                       connection goes) for this cid and pid that comes after the connection line
# relay_sides WSLOG CALCULATOR_PID TEXTEDIT_PID  prints `SIDES calculator=mach|none textedit=mach|none`, and fails unless each
#                                       pid has a `Mach connection` line with its app's bundle id
# relay_errlog                          the job's stderr path inside the prefix
# The caller supplies $stage, and $work with IMAGES. Boot Darling (any `darling shell`) after the compositor is up: launchd
# loads the job then.
# shellcheck disable=SC2154
relay_errlog=/var/log/sugarplum-mach-relay.stderr
# The job's plist, relative to a prefix.
relay_plist=System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist

relay_install() {
    local prefix=$1 sock=$2 log=$3 images=${4:-} relay=/usr/local/libexec/sugarplum-mach-relay
    local program=("$relay")
    mkdir -p "$prefix/usr/local/libexec" "$prefix/usr/local/bin" "$prefix/System/Library/LaunchDaemons" "$prefix/var/log"
    install -m 0755 "$stage/sugarplum-mach-relay" "$prefix$relay"
    if [[ -s $stage/skylight-client-probe ]]; then install -m 0755 "$stage/skylight-client-probe" "$prefix/usr/local/bin/skylight-client-probe"; fi
    rm -f "$prefix$relay_errlog" "$log"
    if [[ -n $images ]]; then
        # launchd drops an image list this long from a job, so a wrapper exports it (as for launchservicesd in
        # sugarplum-vm-apple-lsd.sh).
        printf '%s\n' \
            'export DYLD_SHARED_REGION=private' \
            "export DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
            "export DARLING_DYLD_CACHE_PROBE_IMAGE=$images" \
            'export OBJC_DISABLE_PREOPTIMIZATION=YES' \
            "exec $relay" > "$prefix$relay.sh"
        program=(/bin/bash "$relay.sh")
    fi
    python3 -I - "$prefix/$relay_plist" "$relay_errlog" \
        "/Volumes/SystemRoot$sock" "/Volumes/SystemRoot$log" "${program[@]}" <<'PY'
import plistlib, sys
target, errlog, sock, log, *program = sys.argv[1:]
job = {
    "Label": "org.sugarplum.mach-relay",
    "ProgramArguments": program,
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
    chmod 644 "$prefix/$relay_plist"
}

relay_wait() {
    local log=$1 tries=${2:-100} i
    for ((i = 0; i < tries; i++)); do
        if grep -q 'serving a service port' "$log" 2>/dev/null; then return 0; fi
        sleep .3
    done
    return 1
}

relay_remove() {
    rm -f "$1/$relay_plist"
}

relay_uninstall() {
    relay_remove "$1"
    rm -f "$1/usr/local/libexec/sugarplum-mach-relay" "$1/usr/local/libexec/sugarplum-mach-relay.sh" "$1/usr/local/bin/skylight-client-probe"
}

relay_probe_ids() {
    local cid pid
    cid=$(sed -n 's/^PROBE cid=\([0-9][0-9]*\)$/\1/p' "$1" | head -1)
    pid=$(sed -n 's/^PROBE pid rc=.* expected=\([0-9][0-9]*\).*/\1/p' "$1" | head -1)
    [[ -n $cid && -n $pid ]] || return 1
    printf '%s %s\n' "$cid" "$pid"
}

# The first line of LOG, as `LINENO:TEXT`, with the message and the exact tokens cid=CID and pid=PID. (tracing writes the
# message first and the fields after it, so a token is a whole word: pid=12 does not match pid=123.)
relay_server_line() {
    local log=$1 message=$2 cid=$3 pid=$4
    grep -nF -- "$message" "$log" 2>/dev/null | grep -E -- "[ ]cid=$cid([ ]|$)" | grep -E -- "[ ]pid=$pid([ ]|$)" | head -1
}

relay_server_connected() {
    local line
    line=$(relay_server_line "$1" 'Mach connection' "$2" "$3")
    [[ -n $line ]] || return 1
    printf '%s\n' "${line#*:}"
}

relay_server_disconnected() {
    local connected disconnected
    connected=$(relay_server_line "$1" 'Mach connection' "$2" "$3")
    disconnected=$(relay_server_line "$1" 'window released at disconnect' "$2" "$3")
    [[ -n $connected && -n $disconnected ]] || return 1
    ((${disconnected%%:*} > ${connected%%:*})) || return 1
    printf '%s\n' "${disconnected#*:}"
}

relay_sides() {
    local log=$1 lines calculator=none textedit=none
    [[ -n $2 && -n $3 ]] || return 1
    lines=$(grep -F 'Mach connection' "$log" 2>/dev/null) || true
    if grep -E -- "[ ]pid=$2([ ]|$)" <<< "$lines" | grep -E '[ ]bundle=com\.apple\.calculator([ ]|$)' > /dev/null; then calculator=mach; fi
    if grep -E -- "[ ]pid=$3([ ]|$)" <<< "$lines" | grep -E '[ ]bundle=com\.apple\.textedit([ ]|$)' > /dev/null; then textedit=mach; fi
    echo "SIDES calculator=$calculator textedit=$textedit"
    [[ $calculator == mach && $textedit == mach ]]
}
