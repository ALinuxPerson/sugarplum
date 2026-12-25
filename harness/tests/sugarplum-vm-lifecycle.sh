#!/usr/bin/env bash
# Sourced by the isolated Apple Dock runner. Hold Dock, the compositor and
# launchservicesd open across normal quits, a forced exit and a final relaunch.
# shellcheck disable=SC2154,SC2034
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"

life_log=$logs/wayland.log
calculator=/Volumes/SystemRoot$stage/media/20G1443/root/System/Applications/Calculator.app/Contents/MacOS/Calculator
textedit=/Volumes/SystemRoot$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit
declare -A seen_asns=()

# Verify that the real server process survived, even if launchd can restart it.
server_identity() {
    local pid
    pid=$(ps -C mldr -o pid=,args= | awk '$2=="/System/Library/CoreServices/launchservicesd" {print $1}')
    [[ $pid =~ ^[0-9]+$ ]] || return 1
    awk '{print $1, $22}' "/proc/$pid/stat"
}

session_alive() {
    kill -0 "$ws"
    kill -0 "$app"
    [[ $(server_identity) == "$server" ]] || { echo 'LaunchServices server changed' >&2; return 1; }
}

sample_server() {
    local pid=${server%% *} fds
    [[ -r /proc/$pid/fd ]] || return 1
    fds=(/proc/"$pid"/fd/*)
    awk -v cycle="$1" -v fds="${#fds[@]}" '
        /^VmRSS:/ {rss=$2}
        /^Threads:/ {threads=$2}
        END {printf "%s\t%d\t%d\t%d\n", cycle, rss, threads, fds}
    ' "/proc/$pid/status" >> "$logs/resources.tsv"
}

# Each snapshot is an independent XPC client. Check the entire list, including
# hidden processes, rather than inferring removal from window disappearance.
check_apps() {
    local label=$1 calc_pid=$2 text_pid=$3 file=$logs/$1.list
    local front=${4:-$calc_pid} args=()
    if [[ $front != - ]]; then args=(front); fi
    session_alive
    timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/apple-lsd/apple-lsd-list" "${args[@]}" \
        </dev/null > "$file" 2>> "$logs/probe.log"
    cat "$file"
    verify_list "$file" "$calc_pid" "$text_pid" "$front"
    session_alive
    echo "LIST $label verified"
}

verify_list() {
    local file=$1 calc_pid=$2 text_pid=$3 front=$4 expected actual
    expected=$(
        {
            echo "com.apple.dock $dock_pid"
            if [[ $calc_pid != - ]]; then echo "com.apple.calculator $calc_pid"; fi
            if [[ $text_pid != - ]]; then echo "com.apple.TextEdit $text_pid"; fi
        } | sort
    )
    actual=$(awk '$1=="APP" {print $2,$3}' "$file" | sort)
    if [[ $actual != "$expected" ]]; then
        echo "Unexpected application list in $file, expected $expected" >&2
        return 1
    fi
    awk '$1=="APP" && ($4 !~ /^[1-9][0-9]*$/ || used[$4]++) {exit 1}' "$file" || return 1
    if [[ $front != - ]]; then
        awk -v pid="$front" '$1=="APP" && $3==pid {expected=$4}
            $1=="FRONT" {actual=$2; count++}
            END {exit !(count==1 && expected && expected==actual)}' "$file" || return 1
    fi
}

start_app() {
    local name=$1 exe=$2 images=$3 frame=$4 attempt_dir=$logs/$1
    local first started=$SECONDS deadline=0
    first=$(( $(wc -l < "$life_log") + 1 ))
    mkdir "$attempt_dir"
    # launch_readback is the caller's: these apps are on Apple's SkyLight, as Dock is.
    launch "$name" "$exe" "$images:$apple_skylight" -ApplePersistenceIgnoreState YES
    launched_pid=${app_pids[-1]}
    while :; do
        startup_budget "$name" 1
        kill -0 "$app"
        kill -0 "$launched_pid"
        if owner=$(ready_window "${exe##*/}" "$attempt_dir" "$life_log" "$first" "$frame"); then
            echo "READY $name pid/wid=$owner"
            # The verdict judges the first of each app by the list of when it was ready, since all of them are closed again.
            case $name in
                textedit) apps+=("textedit@$name-ready") ;;
                calc-1) apps+=("calculator@$name-ready") ;;
                *) return ;;
            esac
            apple_skylight_window_list "$sock" "$name-ready" || true
            return
        fi
        if ((SECONDS - started >= deadline)); then echo "$name startup timed out"; return 1; fi
        sleep .25
    done
}

check_focus() {
    local pid=$1 active
    active=$(sed -nE 's/.*app activated pid=([0-9]+) .*/\1/p' "$life_log" | tail -1)
    echo "FOCUS expected=$pid active=$active"
    [[ $pid == "$active" ]]
}

# The compositor uses Darwin PIDs. Signal only the exact staged Calculator
# sharing the daemon's PID namespace. Pin the process before checking identity.
force_calculator_exit() {
    python3 -I - "${server%% *}" "$1" "$calculator" <<'PY'
import os, signal, sys
from pathlib import Path
server, target, exe = sys.argv[1:]
namespace = os.readlink(f"/proc/{server}/ns/pid")
for path in Path("/proc").glob("[0-9]*"):
    try:
        if path.stat().st_uid != os.getuid() or (path / "comm").read_text().strip() != "mldr":
            continue
        fd = os.pidfd_open(int(path.name))
        try:
            if os.readlink(path / "ns/pid") != namespace:
                continue
            if (path / "cmdline").read_bytes().split(b"\0")[0] != os.fsencode(exe):
                continue
            status = (path / "status").read_text().splitlines()
            if any(row.startswith("NSpid:") and row.split()[-1] == target for row in status):
                signal.pidfd_send_signal(fd, signal.SIGKILL)
                print(f"Forced Calculator exit pid={target} host={path.name}")
                sys.exit(0)
        finally:
            os.close(fd)
    except (ProcessLookupError, FileNotFoundError):
        continue
sys.exit("Cannot identify test Calculator")
PY
}

finish_app() {
    local child=$1 status=0 start=$SECONDS
    while kill -0 "$child" 2>/dev/null; do
        if ((SECONDS - start >= 15)); then echo "Exit timeout for $child"; return 1; fi
        sleep .25
    done
    wait "$child" || status=$?
    echo "Exit $child status=$status"
    [[ $2 == forced || $status == 0 ]]
    sleep .5
}

run_lifecycle() {
    local n id calc_pid calc_child text_pid text_child asn mode started=$SECONDS
    local cycles=22
    if [[ $1 == bundles ]]; then
        calculator=/System/Applications/Calculator.app/Contents/MacOS/Calculator
        textedit=/System/Applications/TextEdit.app/Contents/MacOS/TextEdit
        cycles=3
    fi
    while ! grep -q 'window flushed ' "$life_log"; do
        kill -0 "$app"
        ((SECONDS - started < 60)) || return 1
        sample_host
        sleep .25
    done
    dock_pid=$(sed -nE 's/.*window flushed pid=([0-9]+) .*/\1/p' "$life_log" | tail -1)
    server=$(server_identity)
    echo "SESSION daemon_host_pid/start_ticks=$server dock=$dock_pid"
    sleep 1
    aqua_snap "$sock" baseline
    check_apps baseline - -
    printf 'cycle\trss_kib\tthreads\tfds\n' > "$logs/resources.tsv"
    sample_server 0
    for ((n=1; n<=cycles; n++)); do
        id=calc-$n
        mode=normal
        if ((n == 2)); then mode=forced; fi
        echo "CYCLE $n $mode elapsed_s=$SECONDS"
        sample_host
        text_pid=-
        if ((n == 1)); then
            # TextEdit first draws its document window at 586x476 and then makes it 601x491.
            start_app textedit "$textedit" "$selection" 'window flushed.*pos=\(118,54\).*601x491'
            text_pid=${owner%% *}
            text_child=$launched_pid
            sleep 1
            check_apps textedit - "$text_pid" "$text_pid"
            check_focus "$text_pid"
            aqua_snap "$sock" textedit
        fi
        start_app "$id" "$calculator" "$calc" 'window flushed.*size=232x321'
        calc_pid=${owner%% *}
        calc_child=$launched_pid
        sleep .8
        check_focus "$calc_pid"
        check_apps "$id-live" "$calc_pid" "$text_pid"
        asn=$(awk '$2=="com.apple.calculator" {print $4}' "$logs/$id-live.list")
        [[ -n $asn && ! -v seen_asns[$asn] ]] || { echo "Invalid or reused ASN $asn"; return 1; }
        seen_asns[$asn]=1
        if ((n == 1)); then
            windows_up=1
            aqua_snap "$sock" calculator
            aqua_input 18 mouse "$life_log" 500,185
            check_focus "$text_pid"
            check_apps switched "$calc_pid" "$text_pid" "$text_pid"
            aqua_snap "$sock" textedit-return
            aqua_input 12 keys 125 16 -16 -125
            finish_app "$text_child" normal
            app_pids=("$app" "$calc_child")
            check_apps after-textedit "$calc_pid" -
            check_focus "$calc_pid"
            aqua_snap "$sock" calculator-return
        fi
        if [[ $mode == forced ]]; then
            force_calculator_exit "$calc_pid"
        else
            aqua_input 12 keys 125 16 -16 -125
        fi
        finish_app "$calc_child" "$mode"
        app_pids=("$app")
        check_apps "$id-gone" - -
        sample_server "$n"
        if ((n <= 2 || n >= 20 || n == cycles)); then aqua_snap "$sock" "$id-gone"; fi
        echo "REMOVED cycle=$n pid=$calc_pid asn=$asn"
    done
    # Separate transient slide-out animation from a stale running indicator.
    sleep 10
    sample_host
    check_apps settled - -
    aqua_snap "$sock" settled
    apple_skylight_window_list "$sock" settled || true
    sample_server settled
    echo 'Lifecycle list checks completed. Inspect Dock frames and server resource samples.'
}
