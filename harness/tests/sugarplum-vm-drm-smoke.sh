#!/usr/bin/env bash
# Bare-compositor smoke test of `sugarplum-windowserver --backend drm` on a spare VT (default vt8; KDE stays on its own VT, found at run time).
# Runs on the VM from ~/sugarplum-work/stage. Needs seatd, the staged binary at
# $SUGARPLUM_HARNESS_WINDOWSERVER_BIN (default ~/sugarplum-work/bin/sugarplum-windowserver) and sudo (askpass) for chvt, debugfs
# and the uinput helper. Logs go to ~/sugarplum-work/logs/drm-smoke-<timestamp>.XXXXXX/ (harness.log,
# windowserver.log, client.log, drm-state.log, and desktop.png, output.png, after-resume.png, after-vtkey.png).
# Steps: enter the VT and start the compositor; save DRM debugfs state; start the test window; take desktop and
# output screenshots; click and type through the uinput helper; chvt to KDE's VT and back round trip; Ctrl+Alt+F<KDE's VT> through
# the uinput keyboard; stop everything, restore KDE's VT and print "DRM smoke passed". The stock dyld mtime is
# compared before and after. VT safety (watchdog and restore on every exit) comes from sugarplum-vm-vt.sh.
# shellcheck disable=SC2154  # aqua_vt_home_vt is set by aqua_vt_enter in sugarplum-vm-vt.sh
set -Eeuo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
windowserver=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
vt=${SUGARPLUM_HARNESS_VT:-8}
stock=/usr/local/libexec/darling/usr/lib/dyld
logs=$(mktemp -d "$work/logs/drm-smoke-$(date +%Y%m%d-%H%M%S).XXXXXX")
sock=/tmp/aqua-windowserver-drm-smoke.sock
pidfile=$logs/compositor.pid
ws_log=$logs/windowserver.log
client_log=$logs/client.log
client_pid=
export SUDO_ASKPASS=$stage/vm-askpass.sh
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1

# shellcheck source=sugarplum-vm-vt.sh
source "$stage/sugarplum-vm-vt.sh"
# shellcheck source=sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"

log() { printf '%s harness: %s\n' "$(date +%H:%M:%S.%3N)" "$*"; }
fail() { log "FAIL: $*"; exit 1; }

prior=$(stat -c '%y' "$stock")

cleanup() {
    local rc=$?
    trap - EXIT
    if [[ -n $client_pid ]]; then
        kill -TERM "$client_pid" 2>/dev/null || true
        wait "$client_pid" 2>/dev/null || true
    fi
    aqua_vt_restore || rc=1
    rm -f "$sock"
    local after
    after=$(stat -c '%y' "$stock")
    log "Stock dyld mtime before=$prior after=$after"
    [[ $prior == "$after" ]] || rc=1
    if ((rc)); then
        log "DRM smoke FAILED rc=$rc"
        tail -n 12 "$ws_log" 2>/dev/null || true
    fi
    exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# wait_log PATTERN FILE SECONDS [SKIP_LINES]: wait for an extended regex in the lines after SKIP_LINES.
wait_log() {
    local pattern=$1 file=$2 seconds=$3 skip=${4:-0} i
    for ((i = 0; i < seconds * 5; i++)); do
        if tail -n "+$((skip + 1))" "$file" 2>/dev/null | grep -Eq -- "$pattern"; then return 0; fi
        sleep 0.2
    done
    return 1
}

shot() {
    local name=$1
    shift
    timeout 15 /usr/bin/python3 -I "$stage/sugarplum-vm-screenshot.py" "$sock" "$name" "$@" \
        || fail "screenshot $name"
    [[ -s $logs/$name ]] || fail "screenshot file $name missing"
}

log "starting: vt=$vt binary=$windowserver"
[[ -x $windowserver ]] || fail "missing $windowserver"
aqua_vt_enter "$vt" "$pidfile" || fail "could not enter vt $vt"

log "step 1: start the compositor"
rm -f "$sock"
env -u DISPLAY -u WAYLAND_DISPLAY LIBSEAT_BACKEND=seatd SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug SUGARPLUM_WINDOWSERVER_LOG_FILE="$ws_log" \
    "$windowserver" --backend drm --socket "$sock" --width 1280 --height 800 --screenshot-dir "$logs" \
    > "$logs/compositor.out" 2>&1 &
echo $! > "$pidfile"
wait_log 'Smithay DRM compositor started' "$ws_log" 15 || fail "compositor did not start (see $ws_log)"
grep -E 'drm backend device=|renderer gles|input device added' "$ws_log" | head -n 12 || true
kill -0 "$(cat "$pidfile")" || fail "compositor exited"
aqua_check_binaries "$(cat "$pidfile")" '' || fail "stale binaries"

log "step 2: DRM state"
{
    echo '== clients'
    sudo -A cat /sys/kernel/debug/dri/0/clients 2>&1 || true
    echo '== state'
    sudo -A cat /sys/kernel/debug/dri/0/state 2>&1 || true
} > "$logs/drm-state.log"

log "step 3: test window and screenshots"
/usr/bin/python3 -I "$stage/sugarplum-vm-test-window.py" "$sock" --seconds 300 --log "$client_log" > /dev/null 2>&1 &
client_pid=$!
wait_log "window flushed pid=$client_pid " "$ws_log" 15 || fail "compositor never saw the test window flush"
sleep 1
shot desktop.png
shot output.png --output --cursor

log "step 4: click and keys"
skip=$(wc -l < "$client_log")
aqua_input 25 mouse "$ws_log" 360,250 || fail "mouse helper"
aqua_input 15 keys 30 -30 48 -48 || fail "keys helper"
sleep 1
new=$(tail -n "+$((skip + 1))" "$client_log")
grep -Eq 'OP_POINTER_BUTTON .*pressed=1' <<< "$new" || fail "no button press reached the client"
grep -Eq 'OP_POINTER_BUTTON .*pressed=0' <<< "$new" || fail "no button release reached the client"
grep -Eq 'OP_KEYBOARD_KEY .*code=38 pressed=1' <<< "$new" || fail "key 30 did not reach the client"
grep -Eq 'OP_KEYBOARD_KEY .*code=56 pressed=1' <<< "$new" || fail "key 48 did not reach the client"
log "input reached the client"

log "step 5: VT round trip"
lines=$(wc -l < "$ws_log")
sudo -A chvt "$aqua_vt_home_vt" || fail "chvt $aqua_vt_home_vt"
wait_log 'session paused' "$ws_log" 10 "$lines" || fail "no 'session paused'"
kde=
for _ in 1 2 3 4 5; do
    kde=$(aqua_vt_kde_active)
    [[ $kde == *Active=yes ]] && break
    sleep 1
done
log "kde $kde active=$(aqua_vt_active)"
[[ $kde == *Active=yes ]] || fail "KDE session is not active on tty$aqua_vt_home_vt"
sleep 3
lines=$(wc -l < "$ws_log")
sudo -A chvt "$vt" || fail "chvt $vt"
wait_log 'session activated' "$ws_log" 10 "$lines" || fail "no 'session activated'"
sleep 2
shot after-resume.png --output --cursor

log "step 6: Ctrl+Alt+F$aqua_vt_home_vt"
lines=$(wc -l < "$ws_log")
# F1 to F10 are consecutive evdev codes (59 to 68).
((aqua_vt_home_vt <= 10)) || fail "KDE is on VT $aqua_vt_home_vt, which has no F-key shortcut here"
fkey=$((58 + aqua_vt_home_vt))
aqua_input 20 keys 29 56 "$fkey" "-$fkey" -56 -29 || fail "keys helper (vt)"
wait_log "vt switch requested vt=$aqua_vt_home_vt" "$ws_log" 10 "$lines" || fail "no 'vt switch requested vt=$aqua_vt_home_vt'"
wait_log 'session paused' "$ws_log" 10 "$lines" || fail "no 'session paused' after Ctrl+Alt+F1"
for _ in 1 2 3 4 5 6 7 8 9 10; do
    [[ $(aqua_vt_active) == "tty$aqua_vt_home_vt" ]] && break
    sleep 0.5
done
[[ $(aqua_vt_active) == "tty$aqua_vt_home_vt" ]] || fail "tty$aqua_vt_home_vt is not active after Ctrl+Alt+F$aqua_vt_home_vt"
sleep 2
lines=$(wc -l < "$ws_log")
sudo -A chvt "$vt" || fail "chvt $vt (2)"
wait_log 'session activated' "$ws_log" 10 "$lines" || fail "no 'session activated' (2)"
sleep 2
shot after-vtkey.png --output --cursor

log "step 7: stop and restore"
kill -TERM "$client_pid" 2>/dev/null || true
wait "$client_pid" 2>/dev/null || true
client_pid=
aqua_vt_restore || fail "VT restore failed"
wait_log 'exiting reason=' "$ws_log" 5 || log "warning: no 'exiting reason' line"
kde=$(aqua_vt_kde_active)
[[ $kde == *Active=yes ]] || fail "KDE session is not active: $kde"
log "DRM smoke passed"
