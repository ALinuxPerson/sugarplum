#!/usr/bin/env bash
# Offline tests (no VM, no Darling) of the checks that decide whether the Mach relay runners pass, with doctored logs and a
# fake prefix directory. Each section runs the check on input it must accept and on input it must refuse:
#  1. sugarplum-vm-relay.sh: a run passes only with the probe's own cid and pid in the server's `Mach connection` line and
#     the disconnect of that same connection; the plist is removed on every exit path; the socket path is unique per run;
#  2. sugarplum-vm-thermal.sh: the `THERMAL ... host_thermal=` line, with and without the stream;
#  3. sugarplum-vm-apple-skylight.py and the wrappers in sugarplum-vm-native-events.sh: `drawn=` and
#     `APPLE_SKYLIGHT_RESULT` with its startup and menu reasons, removing the saved window state inside the prefix only, and
#     the compositor-exit step;
#  4. sugarplum-vm-memory-entry.sh with a fake `darling` and probe: a Darling that does not boot, or a host file without
#     pattern B, fails the run.
# Needs Bash 5.
# shellcheck disable=SC2034,SC2154 # variables the functions eval'd from the runners read ($stage, $logs, $ws_pid, $app_pids)
set -Eeuo pipefail
((BASH_VERSINFO[0] >= 5)) || { echo "FAIL: needs Bash 5 (this is $BASH_VERSION); run it from the dev shell" >&2; exit 1; }
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL: $*" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# --- 1. the Mach relay runner's checks ------------------------------------------------------------------------------
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$here/sugarplum-vm-relay.sh"

cat > "$tmp/probe.log" <<'LOG'
PROBE loaded /System/Library/PrivateFrameworks/SkyLight.framework/SkyLight
PROBE cid=65538
PROBE pid rc=0 pid=1234 expected=1234
PROBE holding 3000 ms
RESULT PASS
LOG
[[ $(relay_probe_ids "$tmp/probe.log") == '65538 1234' ]] || fail 'relay_probe_ids did not read the probe log'
printf 'PROBE cid=7\nRESULT FAIL\n' > "$tmp/probe-short.log"
if relay_probe_ids "$tmp/probe-short.log" > /dev/null; then fail 'a probe log without a pid gave ids'; fi

# Another client (cid 65540, pid 999) connects and goes while the probe (cid 65538, pid 1234) is there; pid 12 and cid 6553
# are prefixes of the probe's and must not match.
ws=$tmp/windowserver.log
cat > "$ws" <<'LOG'
2026-12-21T12:00:01Z  INFO sugarplum_windowserver_mach: Mach connection pid=999 cid=65540 bundle=com.apple.other flags=0
2026-12-21T12:00:02Z  INFO sugarplum_windowserver_mach: Mach connection pid=1234 cid=65538 bundle=org.sugarplum.probe flags=0
2026-12-21T12:00:05Z  INFO sugarplum_windowserver_base: window released at disconnect cid=65540 pid=999 windows=0
2026-12-21T12:00:05Z  INFO sugarplum_windowserver::ipc: client disconnected (remaining=2)
LOG
[[ $(relay_server_connected "$ws" 65538 1234) == *'pid=1234 cid=65538'* ]] || fail 'the probe connection line was not found'
for wrong in '65538 12' '65538 123' '6553 1234' '65540 1234' '65538 999'; do
    # shellcheck disable=SC2086 # two words
    if relay_server_connected "$ws" $wrong > /dev/null; then fail "a connection line matched cid/pid $wrong"; fi
done
# The old check passed on any `client disconnected` line, and the log has one; the new one wants this connection's own.
grep -q 'client disconnected' "$ws" || fail 'the doctored log lacks the line the old check accepted'
if relay_server_disconnected "$ws" 65538 1234 > /dev/null; then fail "another client's disconnect passed for the probe"; fi
echo '2026-12-21T12:00:06Z  INFO sugarplum_windowserver_base: window released at disconnect cid=65538 pid=1234 windows=1' >> "$ws"
[[ $(relay_server_disconnected "$ws" 65538 1234) == *'cid=65538 pid=1234'* ]] || fail 'the probe disconnect line was not found'
if relay_server_disconnected "$ws" 65538 123 > /dev/null; then fail 'a pid prefix matched the disconnect'; fi
# A disconnect line before the connection line is not the disconnect of that connection.
printf '%s\n%s\n' \
    'x INFO y: window released at disconnect cid=65538 pid=1234 windows=0' \
    'x INFO y: Mach connection pid=1234 cid=65538 bundle=b flags=0' > "$tmp/ordered.log"
if relay_server_disconnected "$tmp/ordered.log" 65538 1234 > /dev/null; then fail 'a disconnect before the connection passed'; fi
# No log at all is a failure, not an error of the check.
if relay_server_connected "$tmp/missing.log" 1 2 > /dev/null; then fail 'a missing log passed'; fi

# The runner itself uses these, and not the old checks.
grep -q 'relay_server_connected' "$here/sugarplum-vm-mach-relay.sh" || fail 'sugarplum-vm-mach-relay.sh does not call relay_server_connected'
grep -q 'relay_server_disconnected' "$here/sugarplum-vm-mach-relay.sh" || fail 'sugarplum-vm-mach-relay.sh does not call relay_server_disconnected'
if grep -q "grep.*client disconnected" "$here/sugarplum-vm-mach-relay.sh"; then fail 'sugarplum-vm-mach-relay.sh still accepts any `client disconnected` line'; fi
if grep -q 'sugarplum-mach-relay-test.sock' "$here/sugarplum-vm-mach-relay.sh"; then fail 'sugarplum-vm-mach-relay.sh still uses the fixed socket path'; fi
grep -q 'mktemp -d /tmp/sugarplum-mach-relay\.' "$here/sugarplum-vm-mach-relay.sh" || fail 'the mach-relay socket directory is not made per run'

# The plist: installed into a fake prefix, it is gone after a run that exits with an error, with a signal, or normally.
mkdir -p "$tmp/stage"
printf '#!/bin/sh\n' > "$tmp/stage/sugarplum-mach-relay"
stage=$tmp/stage
install_and_exit() { # EXIT-STATUS
    local prefix=$tmp/prefix-$1
    (
        trap 'relay_remove "$prefix"' EXIT
        relay_install "$prefix" "$tmp/run/windowserver.sock" "$tmp/mach-relay.log"
        [[ -s $prefix/$relay_plist ]] || exit 99
        exit "$1"
    ) || status=$?
    echo "${status:-0}"
}
status=
[[ $(install_and_exit 3) == 3 ]] || fail 'the install step did not run as expected'
[[ ! -e $tmp/prefix-3/$relay_plist ]] || fail 'the plist is still in the prefix after a failed run'
relay_install "$tmp/prefix-keep" "$tmp/s.sock" "$tmp/l.log"
[[ -s $tmp/prefix-keep/$relay_plist ]] || fail 'relay_install wrote no plist'
relay_remove "$tmp/prefix-keep"
[[ ! -e $tmp/prefix-keep/$relay_plist ]] || fail 'relay_remove left the plist'
relay_remove "$tmp/never-installed" # nothing to remove is not an error
# Both runners that install the relay remove it in their cleanup function, which their EXIT trap runs.
for runner in sugarplum-vm-mach-relay.sh sugarplum-vm-native-events.sh; do
    body=$(sed -n '/^cleanup() {/,/^}/p' "$here/$runner")
    [[ $body == *'relay_remove "$DPREFIX"'* ]] || fail "$runner: cleanup() does not remove the relay plist"
    grep -q '^trap cleanup EXIT' "$here/$runner" || fail "$runner: cleanup is not the EXIT trap"
done

# --- 2. the thermal line ---------------------------------------------------------------------------------------------
# shellcheck source=harness/tests/sugarplum-vm-thermal.sh
source "$here/sugarplum-vm-thermal.sh"
SUGARPLUM_HARNESS_THERMAL_STREAM=0
[[ $(thermal_note x) == 'THERMAL x elapsed_s='*' host_thermal=unknown' ]] || fail 'no stream is not unknown'
SUGARPLUM_HARNESS_THERMAL_STREAM=1
[[ $(thermal_note serious 3<<< 2) == *'host_thermal=serious' ]] || fail 'a sample of 2 is not serious'
thermal_state=unknown
out=$(thermal_note samples 3<<< $'0\n3\n1')
[[ $out == *'host_thermal=fair' ]] || fail "the last of several samples did not win: $out"
for runner in sugarplum-vm-mach-relay.sh sugarplum-vm-memory-entry.sh; do
    grep -q 'thermal_note start' "$here/$runner" && grep -q 'thermal_note end' "$here/$runner" || fail "$runner does not record the thermal state at the start and the end"
done

# --- 3. calculator-apple-skylight's verdict lines ---------------------------------------------------------------------
native=$here/sugarplum-vm-native-events.sh
# The runner's own list and wrappers, taken from the script so that the test cannot drift from it.
eval "$(grep '^apple_skylight_expected_unhandled=(' "$native")"
eval "$(sed -n '/^apple_skylight_window_line() {/,/^}/p;/^apple_skylight_events_line() {/,/^}/p;/^apple_skylight_backing_line() {/,/^}/p;/^apple_skylight_menu_line() {/,/^}/p;/^apple_skylight_result_line() {/,/^}/p;/^apple_skylight_compositor_exit() {/,/^}/p;/^apple_skylight_forget_windows() {/,/^}/p' "$native")"
[[ ${#apple_skylight_expected_unhandled[@]} == 3 ]] || fail 'the expected-unhandled list is not the three routines'
for name in GetNextToFrontProcess HWCaptureWindowListToIOSurface CopyBestManagedDisplayForRect; do
    [[ " ${apple_skylight_expected_unhandled[*]} " == *" $name "* ]] || fail "$name is not in the expected-unhandled list"
done
stage=$here
logs=$tmp/skylight
mkdir -p "$logs"
list() { # FILE PID WID ONSCREEN W H
    printf '{"count":2,"windows":[{"number":1,"owner_pid":1,"bounds":{"x":0,"y":0,"w":1280,"h":22},"onscreen":true,"ordered_in":true},{"number":%d,"owner_pid":%d,"bounds":{"x":10,"y":20,"w":%d,"h":%d},"onscreen":%s,"ordered_in":true}]}\n' \
        "$3" "$2" "$5" "$6" "$4" > "$1"
}
base_log() {
    cat <<'LOG'
INFO sugarplum_windowserver_mach: Mach connection pid=200 cid=65538 bundle=com.apple.calculator flags=0
INFO sugarplum_windowserver_base::operations: window flushed pid=200 wid=100 pos=(10,20) size=232x321 backing=232x321 stride=928 seq=1
INFO sugarplum_windowserver_base::operations: window flushed pid=200 wid=100 pos=(10,20) size=232x321 backing=232x321 stride=928 seq=2
DEBUG sugarplum_windowserver::scene: texture upload pid=200 wid=100 width=232 height=321 upload_us=40
WARN sugarplum_windowserver_mach: unhandled routine=GetNextToFrontProcess id=29700
WARN sugarplum_windowserver_mach: unhandled routine=CopyBestManagedDisplayForRect id=29701
LOG
}
window() { apple_skylight_window_line "$logs/windowserver.log"; }
events() { apple_skylight_events_line "$logs/windowserver.log"; }
result() { apple_skylight_result_line "$logs/windowserver.log"; }
backing() { apple_skylight_backing_line "$logs/windowserver.log"; }
# Up to the menu verdicts below: a run whose window came up, with the clicks turned off.
window_up=1
SUGARPLUM_HARNESS_CALCULATOR_CLICKS=0
rm -f "$logs"/aw-*.json
list "$logs/aw-deadline.json" 200 100 true 232 321
base_log > "$logs/windowserver.log"
[[ $(window) == 'APPLE_SKYLIGHT_WINDOW visible=yes drawn=yes frames=2 wid=100 size=232x321 ordered_in=yes onscreen=yes' ]] || fail "good run window line: $(window)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "good run result: $(result)"
# The informational events line counts the Calculator pid's wakes, fetches (empty ones too) and records, nobody else's.
[[ $(events) == 'APPLE_SKYLIGHT_EVENTS wakes=0 fetches=0 records=0' ]] || fail "no event lines: $(events)"
{
    base_log
    cat <<'LOG'
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=200 cid=65538
DEBUG sugarplum_windowserver_mach::calls: mach event stream pid=200 cid=65538 records=3 bytes=1020 left=false
DEBUG sugarplum_windowserver_mach::calls: mach event stream pid=200 cid=65538 records=0 bytes=0 left=false
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=200 cid=65538
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=2000 cid=65540
DEBUG sugarplum_windowserver_mach::calls: mach event stream pid=2000 cid=65540 records=9 bytes=1 left=true
DEBUG sugarplum_windowserver_mach::calls: mach event stream pid=200 cid=65538 records=12 bytes=4000 left=true
LOG
} > "$logs/windowserver.log"
[[ $(events) == 'APPLE_SKYLIGHT_EVENTS wakes=2 fetches=3 records=15' ]] || fail "event lines: $(events)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "event lines change the verdict: $(result)"
# The informational backing line counts the frames published for the Calculator pid's windows, nobody else's, and does not
# change the verdict either.
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING windows=0 frames=0 opaque=no' ]] || fail "no backing lines: $(backing)"
frame() { echo "DEBUG sugarplum_windowserver_mach::backing: mach backing frame pid=$1 wid=$2 size=1280x24 rows=0..24 opaque_pixels=$3"; }
{ base_log; frame 200 101 0; frame 200 101 0; frame 2000 102 7; } > "$logs/windowserver.log"
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING windows=1 frames=2 opaque=no' ]] || fail "transparent backing frames: $(backing)"
{ base_log; frame 200 101 0; frame 200 103 30720; frame 200 101 0; } > "$logs/windowserver.log"
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING windows=2 frames=3 opaque=yes' ]] || fail "backing frames: $(backing)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "backing lines change the verdict: $(result)"
base_log > "$logs/windowserver.log"
# The menu line: a window of the app's at level 101 that is on screen, in the list of that label alone.
menu() { apple_skylight_menu_line "$logs/windowserver.log" "$1"; }
menu_list() { # FILE PID LEVEL ONSCREEN
    printf '{"count":1,"windows":[{"number":104,"owner_pid":%d,"level":%d,"bounds":{"x":230,"y":24,"w":230,"h":200},"onscreen":%s,"ordered_in":%s}]}\n' \
        "$2" "$3" "$4" "$4" > "$logs/$1"
}
[[ $(menu menu-open) == 'APPLE_SKYLIGHT_MENU label=menu-open onscreen=unknown wid=0 size=0x0' ]] || fail "no menu list: $(menu menu-open)"
menu_list aw-menu-open.json 200 101 true
[[ $(menu menu-open) == 'APPLE_SKYLIGHT_MENU label=menu-open onscreen=yes wid=104 size=230x200' ]] || fail "an open menu: $(menu menu-open)"
for closed in '200 101 false' '200 0 true' '2000 101 true'; do
    # shellcheck disable=SC2086 # three arguments
    menu_list aw-menu-chosen.json $closed
    [[ $(menu menu-chosen) == 'APPLE_SKYLIGHT_MENU label=menu-chosen onscreen=no wid=0 size=0x0' ]] || fail "no open menu ($closed): $(menu menu-chosen)"
done
# With the clicks on, every menu step must have left its menu open or closed as it should; a missing list does not pass.
menu_result() { SUGARPLUM_HARNESS_CALCULATOR_CLICKS=1 result; }
menu_steps() { # OPEN CHOSEN REOPENED BASIC
    menu_list aw-menu-open.json 200 101 "$1"
    menu_list aw-menu-chosen.json 200 101 "$2"
    menu_list aw-menu-reopened.json 200 101 "$3"
    menu_list aw-menu-basic.json 200 101 "$4"
    # The window line reads the newest list that has a window of the app's.
    touch -t 202601010000 "$logs"/aw-menu-*.json
}
menu_steps true false true false
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "good menu steps: $(menu_result)"
[[ $(unset SUGARPLUM_HARNESS_CALCULATOR_CLICKS; result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail 'good menu steps, clicks on by default'
menu_steps false true false true
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-open,menu:menu-chosen,menu:menu-reopened,menu:menu-basic' ]] || fail "bad menu steps: $(menu_result)"
[[ $(unset SUGARPLUM_HARNESS_CALCULATOR_CLICKS; result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-open,'* ]] || fail 'bad menu steps passed with the clicks on by default'
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "menus required without clicks: $(result)"
menu_steps true false false false
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-reopened' ]] || fail "a menu that does not open again: $(menu_result)"
menu_steps true false true false
rm "$logs/aw-menu-basic.json"
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-basic' ]] || fail "a menu step without a window list: $(menu_result)"
# A window that never came up at its size is not ok, however good the rest looks; the menu steps were then never due.
for clicks in 0 1; do
    startup=$(window_up=0 SUGARPLUM_HARNESS_CALCULATOR_CLICKS=$clicks; result)
    [[ $startup == 'APPLE_SKYLIGHT_RESULT degraded reasons=startup' ]] || fail "a failed start, clicks=$clicks: $startup"
done
# The runner does exactly the steps the verdict wants, in that order.
runner_steps=$(sed -nE 's/^ *for step in (.*); do$/\1/p' "$native" | tr ' ' '\n' | sed 's/.*://' | xargs)
wanted_steps=$(sed -n '/^MENU_STEPS = /p' "$here/sugarplum-vm-apple-skylight.py" | grep -oE '"menu-[a-z]+"' | tr -d '"' | xargs)
[[ -n $runner_steps && $runner_steps == "$wanted_steps" ]] || fail "the runner's menu steps ($runner_steps) are not the verdict's ($wanted_steps)"
rm -f "$logs"/aw-menu-*.json
# Mapped but never drawn: no accepted frame, or no texture upload, is not drawn, and the run is degraded.
grep -v 'window flushed' <(base_log) > "$logs/windowserver.log"
[[ $(window) == *'visible=yes drawn=no frames=0 '* ]] || fail "no frame: $(window)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=not-drawn' ]] || fail "no frame result: $(result)"
grep -v 'texture upload' <(base_log) > "$logs/windowserver.log"
[[ $(window) == *'visible=yes drawn=no frames=2 '* ]] || fail "no upload: $(window)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=not-drawn' ]] || fail "no upload result: $(result)"
# Frames and uploads of another pid or window (pid 2000 starts with 200, wid 1000 with 100) do not count.
{
    grep -v 'window flushed\|texture upload' <(base_log)
    echo 'INFO x: window flushed pid=2000 wid=100 size=1x1'
    echo 'INFO x: window flushed pid=200 wid=1000 size=1x1'
    echo 'DEBUG x: texture upload pid=2000 wid=100 width=1'
    echo 'DEBUG x: texture upload pid=200 wid=1000 width=1'
} > "$logs/windowserver.log"
[[ $(window) == *'drawn=no frames=0 '* ]] || fail "neighbouring ids counted: $(window)"
# Not on screen: not visible, so degraded, even with frames.
base_log > "$logs/windowserver.log"
list "$logs/aw-deadline.json" 200 100 false 232 321
[[ $(window) == *'visible=no drawn=yes '*'onscreen=no' ]] || fail "off screen: $(window)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=not-visible' ]] || fail "off screen result: $(result)"
# A window list of pid 20 (a prefix of 200) is not the app's; with no window of the app's pid the line says so.
list "$logs/aw-deadline.json" 20 100 true 232 321
[[ $(window) == 'APPLE_SKYLIGHT_WINDOW visible=no drawn=no frames=0 wid=0 size=0x0 ordered_in=no onscreen=no' ]] || fail "pid prefix: $(window)"
# The newest list that has the app's window wins over an older one.
list "$logs/aw-slow.json" 200 100 false 232 321
touch -t 202601010000 "$logs/aw-slow.json"
list "$logs/aw-deadline.json" 200 100 true 232 321
[[ $(window) == *'visible=yes drawn=yes'* ]] || fail "the newer list was not used: $(window)"
# Routines nobody expected make the result degraded; the expected ones do not.
{ base_log; echo 'WARN x: unhandled routine=SomethingNew id=1'; echo 'WARN x: unhandled routine=Another id=2'; } > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=unhandled:Another+SomethingNew' ]] || fail "unexpected unhandled: $(result)"
# Every expected routine unhandled is still ok.
{
    base_log
    for name in "${apple_skylight_expected_unhandled[@]}"; do echo "WARN x: unhandled routine=$name id=3"; done
} > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "expected unhandled: $(result)"
# No Mach connection for Calculator, and no log: every reason.
grep -v 'Mach connection' <(base_log) > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=no-connection,not-visible,not-drawn' ]] || fail "no connection: $(result)"
rm -f "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=no-connection,not-visible,not-drawn' ]] || fail "no log: $(result)"

# Forgetting Calculator's windows removes its saved state and nothing else, and nothing at all outside the prefix.
forget() { (DPREFIX=$1; apple_skylight_forget_windows) 2>&1; }
prefix=$tmp/state-prefix
saved="$prefix/Users/$(id -un)/Library/Saved Application State"
mkdir -p "$prefix"
forget "$prefix" || fail 'a prefix with no saved state is an error'
mkdir -p "$saved/com.apple.calculator.savedState" "$saved/com.apple.TextEdit.savedState"
touch "$saved/com.apple.calculator.savedState/windows.plist"
forget "$prefix" || fail 'removing the saved state failed'
[[ ! -e $saved/com.apple.calculator.savedState ]] || fail 'the saved state is still there'
[[ -d $saved/com.apple.TextEdit.savedState ]] || fail "another app's saved state was removed"
outside=$tmp/outside
mkdir -p "$outside/com.apple.calculator.savedState"
rm -r "$saved"
ln -s "$outside" "$saved"
! forget "$prefix" > /dev/null || fail 'a saved state folder that leads out of the prefix was accepted'
[[ -d $outside/com.apple.calculator.savedState ]] || fail 'the saved state outside the prefix was removed'
! forget '' > /dev/null || fail 'an empty DPREFIX was accepted'
! forget "$tmp/no-prefix" > /dev/null || fail 'a prefix that does not exist was accepted'

# The compositor-exit step: skipped for an undrawn window, `yes` while the app runs, `no` once it is gone.
base_log > "$logs/windowserver.log"
sleep() { :; } # the 3 s wait and the polling of the real function
app_alive_pid() { command sleep 30 > /dev/null 2>&1 & echo $!; }
ws_pid=$(app_alive_pid)
app_pid=$(app_alive_pid)
app_pids=("$app_pid")
exit_out=$(apple_skylight_compositor_exit); [[ $exit_out == *"APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=yes" ]] || fail "a running app was not reported as surviving: $exit_out"
kill -0 "$app_pid" 2>/dev/null || fail 'the app was stopped by the step'
kill "$app_pid" 2>/dev/null || true
wait "$app_pid" 2>/dev/null || true
ws_pid=$(app_alive_pid)
[[ $(apple_skylight_compositor_exit) == *'APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=no' ]] || fail 'a dead app was reported as surviving'
grep -v 'window flushed' <(base_log) > "$logs/windowserver.log"
ws_pid=$(app_alive_pid)
[[ $(apple_skylight_compositor_exit) == *'APPLE_SKYLIGHT_APP_SURVIVES_COMPOSITOR_EXIT=skipped'* ]] || fail 'an undrawn window did not skip the step'
kill -0 "$ws_pid" 2>/dev/null || fail 'the compositor was stopped although the window was not drawn'
kill "$ws_pid" 2>/dev/null || true
wait "$ws_pid" 2>/dev/null || true
unset -f sleep

# --- 4. the memory entry runner with a fake darling -----------------------------------------------------------------
home=$tmp/home
fake_stage=$home/sugarplum-work/stage
bin=$tmp/bin
mkdir -p "$fake_stage" "$home/sugarplum-work/logs" "$bin"
cp "$here/sugarplum-vm-thermal.sh" "$fake_stage/"
printf 'aqua_prefix_ensure() { return 0; }\n' > "$fake_stage/sugarplum-vm-prefix.sh"
# A probe that behaves like memory-entry-probe on the host file: patterns A and B (B only if FAKE_PROBE_MISSING_B is unset).
cat > "$fake_stage/memory-entry-probe" <<'PROBE'
#!/usr/bin/env bash
file= ; while [[ $# -gt 0 ]]; do case $1 in --file) file=$2; shift 2 ;; *) shift ;; esac; done
printf 'AAAA' > "$file"
if [[ -z ${FAKE_PROBE_MISSING_B:-} ]]; then printf 'BBBB' | dd of="$file" bs=1 seek=16 conv=notrunc 2>/dev/null; fi
echo "INFO file path=$file A@0=AAAA B@16=BBBB C@32=CCCC"
echo 'INFO file-late-write holding'
command sleep 0.5
echo 'CASE anon PASS'
echo 'RESULT PASS'
PROBE
chmod +x "$fake_stage/memory-entry-probe"
# darling: `shell` boots (or not) and runs a probe path given under /Volumes/SystemRoot; the shims keep the runner off the
# host's GNU tools.
cat > "$bin/darling" <<'DARLING'
#!/usr/bin/env bash
case $1 in
    shutdown) exit 0 ;;
    shell)
        shift
        if [[ $1 == uname ]]; then [[ -z ${FAKE_DARLING_BOOT_FAILS:-} ]]; exit; fi
        args=(); for a in "$@"; do args+=("${a#/Volumes/SystemRoot}"); done
        exec "${args[@]}" ;;
esac
DARLING
printf '#!/bin/sh\nwhile [ "$1" = -k ]; do shift 2; done\nshift\nexec "$@"\n' > "$bin/timeout"
printf '#!/bin/sh\necho "2026-01-01 00:00:00.000000000 +0000"\n' > "$bin/stat"
chmod +x "$bin/darling" "$bin/timeout" "$bin/stat"
run_memory_entry() { # the output is in $tmp/memory.out, the status in $memory_status
    memory_status=0
    HOME=$home PATH="$bin:$PATH" bash "$here/sugarplum-vm-memory-entry.sh" > "$tmp/memory.out" 2>&1 || memory_status=$?
}
grep -q '^set -Eeuo pipefail$' "$here/sugarplum-vm-memory-entry.sh" || fail 'sugarplum-vm-memory-entry.sh is not set -Eeuo pipefail'
run_memory_entry
out=$(cat "$tmp/memory.out")
[[ $memory_status == 0 && $out == *'SUMMARY PASS'* ]] || fail "the fake probe run did not pass ($memory_status): $out"
[[ $out == *'THERMAL start'*'host_thermal=unknown'* && $out == *'THERMAL end'* ]] || fail 'the memory entry run did not record the thermal state'
[[ $out == *'host_thermal=unknown logs='* ]] || fail 'the SUMMARY line has no host_thermal'
ls "$home"/sugarplum-work/logs/memory-entry-*/harness.log > /dev/null || fail 'no harness.log'
FAKE_PROBE_MISSING_B=1 run_memory_entry
out=$(cat "$tmp/memory.out")
[[ $memory_status != 0 ]] || fail 'a host file without pattern B passed'
[[ $out == *'HOST file-has-B FAIL'* && $out == *'SUMMARY FAIL'* ]] || fail "missing B was not reported: $out"
FAKE_DARLING_BOOT_FAILS=1 run_memory_entry
out=$(cat "$tmp/memory.out")
[[ $memory_status != 0 && $out == *'SUMMARY FAIL darling did not boot'* ]] || fail "a Darling that does not boot was not a failure ($memory_status): $out"
rm -f /tmp/sugarplum/memory-entry-*.bin 2> /dev/null || true

echo 'relay harness: ok'
