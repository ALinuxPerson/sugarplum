#!/usr/bin/env bash
# Offline tests (no VM, no Darling) of the checks that decide whether the Mach relay runners pass, with doctored logs and a
# fake prefix directory. Each section runs the check on input it must accept and on input it must refuse:
#  1. sugarplum-vm-relay.sh: a run passes only with the probe's own cid and pid in the server's `Mach connection` line and
#     the disconnect of that same connection; the plist is removed on every exit path; the socket path is unique per run;
#     paired passes only with both apps' pids on the relay;
#  2. sugarplum-vm-thermal.sh: the `THERMAL ... host_thermal=` line, with and without the stream;
#  3. sugarplum-vm-apple-skylight.py and .sh, and their use in sugarplum-vm-native-events.sh: `drawn=` and
#     `APPLE_SKYLIGHT_RESULT` with its startup and menu reasons, removing the saved window state inside the prefix only, and
#     the compositor-exit step; layout-de's check of the typed text; and paired's result line, its front-window and menu
#     checks and its list labels;
#  4. sugarplum-vm-memory-entry.sh with a fake `darling` and probe: a Darling that does not boot, or a host file without
#     pattern B, fails the run.
# Needs Bash 5.
# shellcheck disable=SC2016,SC2034,SC2154,SC2329 # literal text of the runners, and variables and stubs the functions eval'd from the runners read ($stage, $logs, $ws_pid, $app_pids)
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
2026-12-21T12:00:01Z  INFO sugarplum_windowserver_mach::handshake: Mach connection pid=999 cid=65540 bundle=com.apple.other flags=0
2026-12-21T12:00:02Z  INFO sugarplum_windowserver_mach::handshake: Mach connection pid=1234 cid=65538 bundle=org.sugarplum.probe flags=0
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

# paired: Calculator (pid 12) and TextEdit (pid 34) both on the relay. Pids 123 and 340 are too, with these as prefixes.
sides=$tmp/sides.log
cat > "$sides" <<'LOG'
x INFO y: Mach connection pid=123 cid=65538 bundle=com.apple.calculator flags=0
x INFO y: Mach connection pid=340 cid=65539 bundle=com.apple.textedit flags=0
x INFO y: window created pid=34 wid=100
LOG
sides_of() { relay_sides "$sides" "$@" || echo refused; }
[[ $(sides_of 12 34) == $'SIDES calculator=none textedit=none\nrefused' ]] || fail "pids that these are prefixes of: $(sides_of 12 34)"
echo 'x INFO y: Mach connection pid=12 cid=65540 bundle=com.apple.calculatorhelper flags=0' >> "$sides"
[[ $(sides_of 12 340) == $'SIDES calculator=none textedit=mach\nrefused' ]] || fail "another bundle passed for Calculator: $(sides_of 12 340)"
echo 'x INFO y: Mach connection pid=12 cid=65541 bundle=com.apple.calculator flags=0' >> "$sides"
[[ $(sides_of 12 34) == $'SIDES calculator=mach textedit=none\nrefused' ]] || fail "a TextEdit off the relay: $(sides_of 12 34)"
echo 'x INFO y: Mach connection pid=34 cid=65542 bundle=com.apple.textedit flags=0' >> "$sides"
[[ $(sides_of 12 34) == 'SIDES calculator=mach textedit=mach' ]] || fail "the right sides: $(sides_of 12 34)"
[[ $(sides_of 34 12) == $'SIDES calculator=none textedit=none\nrefused' ]] || fail "swapped pids: $(sides_of 34 12)"
[[ $(sides_of 12 '') == refused && $(sides_of '' 34) == refused ]] || fail 'an empty pid passed'
if relay_sides "$tmp/missing.log" 12 34 > /dev/null; then fail 'a missing log passed the sides check'; fi
grep -qE '^ *relay_sides .*\|\| \{ .*exit 1; \}$' "$here/sugarplum-vm-native-events.sh" || fail 'the native runner does not fail when an app is off the relay'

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
relay_program() { # PREFIX: the job's program and arguments
    python3 -I -c 'import plistlib, sys; print(*plistlib.load(open(sys.argv[1], "rb"))["ProgramArguments"])' "$1/$relay_plist"
}
[[ $(relay_program "$tmp/prefix-keep") == /usr/local/libexec/sugarplum-mach-relay ]] || fail 'the job does not run the relay itself'
# With an image list the job runs a wrapper, which exports the list and execs the relay.
work=/home/tester/work relay_install "$tmp/prefix-cache" "$tmp/s.sock" "$tmp/l.log" /A/One:/B/Two
[[ $(relay_program "$tmp/prefix-cache") == '/bin/bash /usr/local/libexec/sugarplum-mach-relay.sh' ]] || fail 'the job does not run the wrapper'
wrapper=$tmp/prefix-cache/usr/local/libexec/sugarplum-mach-relay.sh
[[ $(sed -n 's/^export DARLING_DYLD_CACHE_PROBE_IMAGE=//p' "$wrapper") == /A/One:/B/Two ]] || fail 'the wrapper lost the image list'
[[ $(sed -n 's/^export DYLD_SHARED_CACHE_DIR=//p' "$wrapper") == /Volumes/SystemRoot/home/tester/work/media/dyld ]] || fail 'the wrapper has the wrong cache'
[[ $(tail -1 "$wrapper") == 'exec /usr/local/libexec/sugarplum-mach-relay' ]] || fail 'the wrapper does not exec the relay'
relay_remove "$tmp/prefix-keep"
[[ ! -e $tmp/prefix-keep/$relay_plist ]] || fail 'relay_remove left the plist'
relay_remove "$tmp/never-installed" # nothing to remove is not an error
relay_uninstall "$tmp/never-installed"
# Uninstalling leaves no binary of ours for the binaries check of a later run without the relay.
relay_uninstall "$tmp/prefix-cache"
[[ -z $(find "$tmp/prefix-cache" -type f) ]] || fail "relay_uninstall left $(find "$tmp/prefix-cache" -type f)"
# Every runner that installs the relay removes it in its cleanup function, which its EXIT trap runs. For the desktop session the
# launcher does it (test-sddm-session.sh).
for runner in $(grep -lE '^ *relay_install ' "$here"/sugarplum-vm-*.sh); do
    runner=${runner##*/}
    [[ $runner != sugarplum-vm-desktop.sh ]] || continue
    body=$(sed -n '/^cleanup() {/,/^}/p' "$here/$runner")
    [[ $body == *'relay_remove "$DPREFIX"'* || $body == *'relay_uninstall "$DPREFIX"'* ]] || fail "$runner: cleanup() does not remove the relay plist"
    grep -q '^trap cleanup EXIT' "$here/$runner" || fail "$runner: cleanup is not the EXIT trap"
done
for runner in sugarplum-vm-mach-relay.sh sugarplum-vm-native-events.sh sugarplum-vm-finder.sh sugarplum-vm-dock.sh; do
    [[ $(grep -c '^relay_install ' "$here/$runner") == 1 ]] || fail "$runner does not install the relay in exactly one place"
done
# What prepares a prefix removes the relay that a killed run left.
grep -q '^relay_uninstall "$prefix"' "$here/sugarplum-vm-apple-lsd.sh" || fail 'the wrapper does not remove a leftover relay'
# Finder's runner has the compositor up before Darling's first boot, when launchd starts the relay, and gives Finder what an
# app on Apple's SkyLight needs and nothing of ours.
finder=$here/sugarplum-vm-finder.sh
order=$(grep -nE '^(apple_skylight_forget_windows|apple_skylight_keyboard_layout|relay_install|aqua_backend_enter|timeout -k 3 25 darling shell uname|relay_wait|aqua_check_binaries|timeout -k 3 "\$finder_timeout" darling shell) ?' "$finder" | sed -E 's/^[0-9]+:([a-z_]+).*/\1/' | xargs)
[[ $order == 'apple_skylight_forget_windows apple_skylight_keyboard_layout relay_install aqua_backend_enter timeout relay_wait aqua_check_binaries timeout' ]] || fail "the order of the Finder runner's steps: $order"
finder_launch=$(sed -n '/^timeout -k 3 "$finder_timeout"/,/^app=/p' "$finder")
for each in '$logs/layer-readback.log' 'SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot$sock' '$trace_inserts:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib' 'DYLD_PRINT_LIBRARIES=1'; do
    [[ $finder_launch == *"$each"* ]] || fail "Finder's launch line lacks $each"
done
if [[ $finder_launch == *SUGARPLUM_SKYLIGHT_* || $finder_launch == *sugarplum_skylight_ffi* ]]; then fail "Finder's launch line still has variables of our SkyLight"; fi
# A static window has one frame on this path (sequence 1), so the alert is taken from its first frame at its place.
alert_line=$(grep -E '^ *alert=\$\(sed ' "$finder")
alert_in() { local logs=$tmp/alert alert; mkdir -p "$logs"; printf '%s\n' "$@" > "$logs/wayland.log"; eval "$alert_line"; echo "$alert"; }
alert_frame='INFO x: window flushed pid=94 wid=107 pos=(510,148) size=260x284 backing=520x568 stride=2080 seq=1'
[[ $(alert_in "$alert_frame") == 107 ]] || fail "the iCloud alert's only frame is not recognized"
[[ -z $(alert_in "${alert_frame/510,148/0,0}" "${alert_frame/260x284/1280x800}") ]] || fail 'another window is taken for the iCloud alert'
grep -q '^images+=:$apple_skylight$' "$finder" || fail "Finder does not get Apple's SkyLight"
grep -q '^launch_readback=1$' "$finder" || fail "the menus runner's apps do not get the readback library"
# launch() gives an app on Apple's SkyLight both libraries, last, and the readback library's socket and log; another app neither.
launched() { # LAUNCH_READBACK: the command line it starts
    (
        launch_readback=$1 probe=$tmp stage=$here sock=/run/ws.sock work=/w attempt_dir=$tmp/launched app_pids=()
        printf '/A/One\n' > "$tmp/calculator-boundary-selection.txt"
        mkdir -p "$attempt_dir"
        timeout() { printf '%s\n' "$@"; }
        # shellcheck source=harness/tests/sugarplum-vm-apps.sh
        source "$here/sugarplum-vm-apps.sh"
        launch calculator /C/Calculator /A/One > /dev/null
        wait
        cat "$attempt_dir/app.log"
    )
}
inserts=DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib
for each in "$inserts:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib" \
    SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot/run/ws.sock "SUGARPLUM_LAYER_READBACK_LOG_FILE=/Volumes/SystemRoot$tmp/launched/layer-readback.log"; do
    grep -qxF "$each" <<< "$(launched 1)" || fail "launch() with launch_readback=1 lacks $each"
done
grep -qxF "$inserts" <<< "$(launched '')" || fail 'launch() inserts something else without launch_readback=1'
if launched '' | grep -q READBACK; then fail 'launch() sets the readback variables without launch_readback=1'; fi
# Both runners give the apps and the compositor the same layout, and the apps theirs before Darling's launchd is up.
for runner in "$finder" "$here/sugarplum-vm-native-events.sh" "$here/sugarplum-vm-dock.sh"; do
    [[ $(grep -oE '^(apple_skylight_keyboard_layout "\$keyboard_layout"|relay_install)' "$runner" | cut -d' ' -f1 | xargs) == 'apple_skylight_keyboard_layout relay_install' ]] \
        || fail "${runner##*/} does not choose the apps' keyboard layout before it installs the relay"
    grep -q '^ *SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT="$keyboard_layout" ' "$runner" || fail "${runner##*/} does not give the compositor the layout"
done
# So does the Dock runner in every mode, and it gives Dock what an app on Apple's SkyLight needs and nothing of ours.
dock=$here/sugarplum-vm-dock.sh
order=$(sed -n '/^trap cleanup EXIT/,$p' "$dock" | grep -oE '^(apple_skylight_forget_windows|apple_skylight_keyboard_layout|relay_install|aqua_backend_enter|timeout -k 3 25 darling shell uname|relay_wait|aqua_check_binaries|readback_setup "\$logs"|timeout -k 3 "\$dock_timeout" darling shell)|source "\$stage/sugarplum-vm-dock-setup' | awk '{print $1}' | xargs)
[[ $order == 'source apple_skylight_forget_windows apple_skylight_keyboard_layout relay_install aqua_backend_enter timeout relay_wait aqua_check_binaries readback_setup timeout' ]] || fail "the order of the Dock runner's steps: $order"
dock_launch=$(sed -n '/^timeout -k 3 "$dock_timeout"/,/^app=/p' "$dock")
for each in '"${readback_env[@]}"' '$trace_inserts$readback_inserts"' 'DYLD_PRINT_LIBRARIES=1'; do
    [[ $dock_launch == *"$each"* ]] || fail "Dock's launch line lacks $each"
done
grep -q '^launch_readback=1$' "$dock" || fail "Dock and the lifecycle apps do not get the readback library"
grep -q '^images+=.*:$apple_skylight$' "$dock" || fail "Dock does not get Apple's SkyLight"
grep -q '^    launch "$name" "$exe" "$images:$apple_skylight" ' "$here/sugarplum-vm-lifecycle.sh" || fail "the lifecycle apps do not get Apple's SkyLight"
if grep -nE 'SUGARPLUM_SKYLIGHT_|sugarplum_skylight|skylight\.log' "$dock" "$here/sugarplum-vm-dock-launch.sh" "$here/sugarplum-vm-lifecycle.sh"; then fail 'the Dock runner still has something of our SkyLight'; fi
finder_launch=$(sed -n '/^    timeout -k 3 240 darling shell/,/^    finder_host_pid=/p' "$here/sugarplum-vm-dock-launch.sh")
for each in '$finder_dir/layer-readback.log' 'SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot$sock' '$trace_inserts:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib' 'DYLD_PRINT_LIBRARIES=1'; do
    [[ $finder_launch == *"$each"* ]] || fail "Finder's launch line in dock-launch lacks $each"
done
if [[ $finder_launch == *SUGARPLUM_SKYLIGHT_* || $finder_launch == *sugarplum_skylight_ffi* ]]; then fail "Finder's launch line in dock-launch still has variables of our SkyLight"; fi
grep -q '^    finder_images=.*:$apple_skylight"$' "$here/sugarplum-vm-dock-launch.sh" || fail "Finder does not get Apple's SkyLight in dock-launch"
grep -q '^apple_skylight_forget_windows com.apple.calculator com.apple.finder com.apple.TextEdit$' "$dock" || fail "the Dock runner does not forget the apps' windows"
# SkyLight opens login by its short name, and only an exact path is taken from the cache. The mach-relay runner uses the same list.
skylight_images=$(source "$here/sugarplum-vm-apple-skylight.sh"; echo "$apple_skylight")
[[ :$skylight_images: == *:/System/Library/PrivateFrameworks/login.framework/login:* ]] || fail "the short path of login is not in \$apple_skylight: $skylight_images"
grep -q '^images=.*:$apple_skylight$' "$here/sugarplum-vm-mach-relay.sh" || fail "the mach-relay probe does not get Apple's SkyLight"
# Calculator gets its environment from the file dock-setup.sh writes for RunningBoard, in dock-launch and in the desktop session:
# Apple's SkyLight and nothing of ours.
rbs_stage=$tmp/rbs-stage
mkdir -p "$rbs_stage/dist/experiments/big-sur-cache"
printf '/A/One\n/B/Two\n' > "$rbs_stage/dist/experiments/big-sur-cache/calculator-boundary-selection.txt"
cp "$here/sugarplum-vm-os-log.sh" "$rbs_stage/"
rbs_env() { # [APP_LOG]: the file dock-setup.sh writes
    (
        unset SUGARPLUM_HARNESS_APP_LOG SUGARPLUM_HARNESS_OS_LOG_DEBUG SUGARPLUM_HARNESS_DOCK_SWEEP
        if [[ -n ${1:-} ]]; then SUGARPLUM_HARNESS_APP_LOG=$1; fi
        DPREFIX=$tmp/rbs-prefix stage=$rbs_stage logs=$tmp/rbs-logs sock=/run/ws.sock work=/home/tester/work
        mkdir -p "$DPREFIX" "$logs"
        # shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
        source "$here/sugarplum-vm-apple-skylight.sh"
        # shellcheck source=harness/tests/sugarplum-vm-dock-setup.sh
        source "$here/sugarplum-vm-dock-setup.sh"
        cat "$DPREFIX/var/db/sugarplum-runningboard.env"
    )
}
rbs_file=$(rbs_env)
apple_images=/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight:/System/Library/PrivateFrameworks/WatchdogClient.framework/Versions/A/WatchdogClient:/System/Library/PrivateFrameworks/login.framework/login
for each in "SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot/run/ws.sock" \
    "SUGARPLUM_LAYER_READBACK_LOG_FILE=/Volumes/SystemRoot$tmp/rbs-logs/calculator/layer-readback.log" \
    "SUGARPLUM_RBS_CHILD_LOG=/Volumes/SystemRoot$tmp/rbs-logs/calculator/app.log" \
    DYLD_PRINT_LIBRARIES=1 SUGARPLUM_LOG=info,sugarplum_layer_readback=debug \
    "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib"; do
    grep -qxF "$each" <<< "$rbs_file" || fail "Calculator's environment lacks $each"
done
grep -qE "^DARLING_DYLD_CACHE_PROBE_IMAGE=.*:/A/One:/B/Two:$apple_images\$" <<< "$rbs_file" || fail "Calculator does not get Apple's SkyLight from RunningBoard"
if grep -qE 'SUGARPLUM_SKYLIGHT_|sugarplum_skylight' <<< "$rbs_file"; then fail "Calculator's environment still has variables of our SkyLight"; fi
[[ -d $tmp/rbs-logs/calculator ]] || fail "dock-setup.sh does not make Calculator's log directory"
grep -qx 'SUGARPLUM_LOG=info,x=trace' <<< "$(rbs_env x=trace)" || fail 'Calculator does not get SUGARPLUM_HARNESS_APP_LOG'
# The runner's cleanup reports once Dock was started, and checks the image of Dock and of each app that was started too.
dock_verdict() { # WRONG_APP APP...: the steps of cleanup() with Dock and these apps started, and the status it exits with
    local wrong=$1 rc=0 prior=x stock=x name app_log logs=$tmp/dock-verdict
    shift
    rm -rf "$logs"
    mkdir -p "$logs"
    for name; do
        if [[ $name == dock ]]; then : > "$logs/app.log"; else mkdir "$logs/$name"; : > "$logs/$name/app.log"; fi
    done
    (
        stat() { echo x; }
        apple_skylight_report() { echo report; }
        apple_skylight_image_line() { echo "$1"; [[ $1 != "$wrong" ]]; }
        apple_skylight_verdict() { echo verdict; }
        eval "$(sed -n '/^    if .*apple_skylight_report; fi$/,/apple_skylight_verdict/p' "$dock")"
        echo "rc=$rc"
    ) | grep -v '^Stock dyld' | xargs
}
[[ $(dock_verdict none dock) == 'report dock verdict rc=0' ]] || fail "Dock alone: $(dock_verdict none dock)"
[[ $(dock_verdict none dock calculator finder) == 'report dock calculator finder verdict rc=0' ]] || fail "all three: $(dock_verdict none dock calculator finder)"
for wrong in dock calculator finder; do
    [[ $(dock_verdict "$wrong" dock calculator finder) == 'report dock calculator finder verdict rc=1' ]] || fail "the wrong SkyLight in $wrong passed"
done
[[ $(dock_verdict none) == rc=0 ]] || fail 'a report without Dock'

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

# --- 3. the native runner's verdict lines -------------------------------------------------------------------------------
native=$here/sugarplum-vm-native-events.sh
# The shared wrappers, and the runner's own list and functions, taken from the script so that the test cannot drift from it.
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$here/sugarplum-vm-apple-skylight.sh"
eval "$(grep '^apple_skylight_expected_unhandled=(' "$native")"
eval "$(sed -n '/^apple_skylight_menu_line() {/,/^}/p;/^apple_skylight_compositor_exit() {/,/^}/p;/^check_front() {/,/^}/p;/^check_menu() {/,/^}/p' "$native")"
# What a mode judges, from the runner's own case.
use_mode() { mode=$1; eval "$(sed -n '/^case \$mode in/,/^esac/p' "$native")"; }
use_mode calculator
[[ ${apple_skylight_expected_unhandled[*]} == HWCaptureWindowListToIOSurface ]] || fail 'the expected-unhandled list is not the one routine'
[[ $(grep '^apple_skylight_expected_unhandled=(' "$finder") == 'apple_skylight_expected_unhandled=(HWCaptureWindowListToIOSurface)' ]] || fail "Finder's expected-unhandled list is not the one routine"
stage=$here
logs=$tmp/skylight
mkdir -p "$logs"
list() { # FILE PID WID ONSCREEN W H
    printf '{"count":2,"windows":[{"number":1,"owner_pid":1,"bounds":{"x":0,"y":0,"w":1280,"h":22},"onscreen":true,"ordered_in":true},{"number":%d,"owner_pid":%d,"bounds":{"x":10,"y":20,"w":%d,"h":%d},"onscreen":%s,"ordered_in":true}]}\n' \
        "$3" "$2" "$5" "$6" "$4" > "$1"
}
base_log() {
    cat <<'LOG'
INFO sugarplum_windowserver_mach::handshake: Mach connection pid=200 cid=65538 bundle=com.apple.calculator flags=0
INFO sugarplum_windowserver_base::operations::frames: window flushed pid=200 wid=100 pos=(10,20) size=232x321 backing=232x321 stride=928 seq=1
INFO sugarplum_windowserver_base::operations::frames: window flushed pid=200 wid=100 pos=(10,20) size=232x321 backing=232x321 stride=928 seq=2
DEBUG sugarplum_windowserver::scene: texture upload pid=200 wid=100 width=232 height=321 upload_us=40
WARN sugarplum_windowserver_mach::request: unhandled routine=HWCaptureWindowListToIOSurface id=29700
LOG
}
window() { apple_skylight_window_line "$logs/windowserver.log" "${1:-calculator}"; }
events() { apple_skylight_events_line "$logs/windowserver.log" "${1:-calculator}"; }
result() { apple_skylight_result_line "$logs/windowserver.log"; }
backing() { apple_skylight_backing_line "$logs/windowserver.log" "${1:-calculator}"; }
# Up to the menu verdicts below: a run whose window came up, with the clicks turned off.
windows_up=1
SUGARPLUM_HARNESS_CALCULATOR_CLICKS=0
rm -f "$logs"/aw-*.json
list "$logs/aw-deadline.json" 200 100 true 232 321
base_log > "$logs/windowserver.log"
[[ $(window) == 'APPLE_SKYLIGHT_WINDOW app=calculator visible=yes drawn=yes frames=2 wid=100 size=232x321 ordered_in=yes onscreen=yes' ]] || fail "good run window line: $(window)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "good run result: $(result)"
# The informational events line counts the Calculator pid's wakes, fetches (empty ones too) and records, nobody else's.
[[ $(events) == 'APPLE_SKYLIGHT_EVENTS app=calculator wakes=0 fetches=0 records=0' ]] || fail "no event lines: $(events)"
{
    base_log
    cat <<'LOG'
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=200 cid=65538
DEBUG sugarplum_windowserver_mach::connection: mach event stream pid=200 cid=65538 records=3 bytes=1020 left=false
DEBUG sugarplum_windowserver_mach::connection: mach event stream pid=200 cid=65538 records=0 bytes=0 left=false
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=200 cid=65538
DEBUG sugarplum_windowserver_mach::events: mach event wake pid=2000 cid=65540
DEBUG sugarplum_windowserver_mach::connection: mach event stream pid=2000 cid=65540 records=9 bytes=1 left=true
DEBUG sugarplum_windowserver_mach::connection: mach event stream pid=200 cid=65538 records=12 bytes=4000 left=true
LOG
} > "$logs/windowserver.log"
[[ $(events) == 'APPLE_SKYLIGHT_EVENTS app=calculator wakes=2 fetches=3 records=15' ]] || fail "event lines: $(events)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "event lines change the verdict: $(result)"
# The informational backing line counts the frames published for the Calculator pid's windows, nobody else's, and does not
# change the verdict either.
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING app=calculator windows=0 frames=0 opaque=no' ]] || fail "no backing lines: $(backing)"
frame() { echo "DEBUG sugarplum_windowserver_mach::backing: mach backing frame pid=$1 wid=$2 size=1280x24 rows=0..24 opaque_pixels=$3"; }
{ base_log; frame 200 101 0; frame 200 101 0; frame 2000 102 7; } > "$logs/windowserver.log"
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING app=calculator windows=1 frames=2 opaque=no' ]] || fail "transparent backing frames: $(backing)"
{ base_log; frame 200 101 0; frame 200 103 30720; frame 200 101 0; } > "$logs/windowserver.log"
[[ $(backing) == 'APPLE_SKYLIGHT_BACKING app=calculator windows=2 frames=3 opaque=yes' ]] || fail "backing frames: $(backing)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "backing lines change the verdict: $(result)"
# The informational latency line is for the pid of Calculator's connection, in the modes with one app, whose clicks are all its own.
latency() { apple_skylight_latency_line "$logs/windowserver.log"; }
{
    base_log
    echo '2026-12-23T08:52:41.000000Z DEBUG sugarplum_windowserver_base::input: button code=272 pressed=true'
    echo '2026-12-23T08:52:41.500000Z  INFO sugarplum_windowserver_base::operations::frames: window flushed pid=2000 wid=100 size=1x1'
    echo '2026-12-23T08:52:42.100000Z  INFO sugarplum_windowserver_base::operations::frames: window flushed pid=200 wid=100 size=1x1'
} > "$logs/windowserver.log"
[[ $(latency) == 'APPLE_SKYLIGHT_LATENCY pid=200 presses=1 answered=1 median_ms=1100 max_ms=1100 slow=1 no_frame=0' ]] || fail "latency: $(latency)"
[[ -z $(use_mode paired; latency) ]] || fail 'a latency line in paired'
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "a slow press changes the verdict: $(result)"
: > "$logs/windowserver.log"
[[ $(latency) == 'APPLE_SKYLIGHT_LATENCY none (no Mach connection logged)' ]] || fail "latency without a connection: $(latency)"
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
# A start that failed is not ok in any mode.
for each in paired calculator layout-de textedit-windows; do
    [[ $(use_mode "$each"; windows_up=0; result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=startup'* ]] || fail "a failed start passed in $each"
done
menu_steps true false false false
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-reopened' ]] || fail "a menu that does not open again: $(menu_result)"
menu_steps true false true false
rm "$logs/aw-menu-basic.json"
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=menu:menu-basic' ]] || fail "a menu step without a window list: $(menu_result)"
# A window that never came up at its size is not ok, however good the rest looks; the menu steps were then never due.
for clicks in 0 1; do
    startup=$(windows_up=0 SUGARPLUM_HARNESS_CALCULATOR_CLICKS=$clicks; result)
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
[[ $(window) == 'APPLE_SKYLIGHT_WINDOW app=calculator visible=no drawn=no frames=0 wid=0 size=0x0 ordered_in=no onscreen=no' ]] || fail "pid prefix: $(window)"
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

# TextEdit: the same lines in the modes with it alone, and both apps in paired, which does not require calculator's menu steps.
# TextEdit's window is judged by the list of when both were ready there, since the run closes it.
text_log() { base_log | sed 's/pid=200 cid=65538 bundle=com.apple.calculator/pid=300 cid=65540 bundle=com.apple.textedit/; s/pid=200 wid=100/pid=300 wid=106/; /unhandled/d'; }
rm -f "$logs"/aw-*.json
list "$logs/aw-deadline.json" 300 106 true 601 491
text_log > "$logs/windowserver.log"
for each in layout-de textedit-windows; do
    use_mode "$each"
    [[ $(window "${apps[0]}") == 'APPLE_SKYLIGHT_WINDOW app=textedit visible=yes drawn=yes frames=2 wid=106 size=601x491 ordered_in=yes onscreen=yes' ]] || fail "TextEdit's window line in $each: $(window "${apps[0]}")"
    [[ $(SUGARPLUM_HARNESS_CALCULATOR_CLICKS=1; result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "TextEdit's result in $each: $(result)"
    [[ $(latency) == 'APPLE_SKYLIGHT_LATENCY pid=300 '* ]] || fail "TextEdit's latency in $each: $(latency)"
done
{ text_log; echo 'WARN x: unhandled routine=SetWindowListAlpha id=1'; } > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=unhandled:SetWindowListAlpha' ]] || fail "TextEdit's unhandled routine: $(result)"
# The layout the first app has, by the last of its own lines: a wrong or missing one degrades the result, and fails layout-de.
layout() { apple_skylight_layout_line "$logs/windowserver.log"; }
letters() { echo "DEBUG sugarplum_windowserver_mach::connection: key translation layout pid=$1 letters=$2"; }
use_layout() { # MODE [LAYOUT]: the mode's app, and the letters the runner expects, from its own lines
    unset SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT
    if (($# > 1)); then local SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=$2; fi
    use_mode "$1"
    eval "$(sed -n '/^keyboard_layout=/p;/^if .*; then keyboard_layout=de; fi$/p;/^apple_skylight_expected_letters=/p' "$native")"
}
layout_status() { # RC: the status cleanup() exits with
    local rc=$1
    eval "$(sed -n '/^    if \[\[ $mode == layout-de \]\]/,/^    fi/p' "$native")"
    echo "$rc"
}
use_layout layout-de
{ text_log; letters 300 qwertyuiop; letters 300 qwertzuiop; letters 3000 qwertyuiop; } > "$logs/windowserver.log"
[[ $(layout) == 'APPLE_SKYLIGHT_LAYOUT app=textedit pid=300 letters=qwertzuiop expected=qwertzuiop' ]] || fail "German: $(layout)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "German in layout-de: $(result)"
[[ $(layout_status 0) == 0 && $(layout_status 3) == 3 ]] || fail "German changes layout-de's exit status"
{ text_log; letters 300 qwertzuiop; letters 300 qwertyuiop; } > "$logs/windowserver.log"
[[ $(layout) == 'APPLE_SKYLIGHT_LAYOUT app=textedit pid=300 letters=qwertyuiop expected=qwertzuiop' ]] || fail "US in layout-de: $(layout)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=layout:qwertyuiop' ]] || fail "US in layout-de: $(result)"
[[ $(layout_status 0) == 1 && $(layout_status 3) == 3 ]] || fail 'US does not fail layout-de'
{ text_log; letters 3000 qwertzuiop; } > "$logs/windowserver.log"
[[ $(layout) == 'APPLE_SKYLIGHT_LAYOUT app=textedit pid=300 letters=none expected=qwertzuiop' ]] || fail "no layout: $(layout)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=layout:none' ]] || fail "no layout in layout-de: $(result)"
[[ $(layout_status 0) == 1 ]] || fail 'no layout does not fail layout-de'
# The text layout-de typed: the runner's own steps, with a compositor that writes $shown for a picture, and ImageMagick
# stubs that take every picture for a 1x or 2x desktop and crop it to its text and the crop's own arguments.
mkdir "$tmp/text-bin" "$tmp/text-logs"
cat > "$tmp/text-bin/shot" <<'SHOT'
#!/bin/sh
[ -n "$shown" ] || exit 1
printf '%s' "$shown" > "$text_logs/$3"
SHOT
printf '#!/bin/sh\necho "$text_size"\n' > "$tmp/text-bin/identify"
printf '#!/bin/sh\ncat "$1"\necho " $3"\n' > "$tmp/text-bin/convert"
printf '#!/bin/sh\nexit 1\n' > "$tmp/text-bin/spectacle"
chmod +x "$tmp/text-bin/"*
typed_text() { # BACKEND SIZE SHOWN: what the mode prints, with its exit status last
    local status=0
    set +e # so that `set -e` counts in the subshell, as in the runner
    (
        set -Eeuo pipefail
        export PATH=$tmp/text-bin:$PATH text_logs=$tmp/text-logs text_size=$2 shown=$3
        SUGARPLUM_HARNESS_BACKEND=$1 SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$tmp/text-bin/shot stage=$here logs=$text_logs sock=unused
        mode=layout-de failed_checks=0
        source "$here/sugarplum-vm-backend.sh"
        source "$here/sugarplum-vm-pixels.sh"
        eval "$(sed -n '/^check_layout_text() {/,/^}/p' "$native")"
        layout_de_text=("$(printf 'qwertz y" 51x16+122+141\n' | sha256sum | cut -d' ' -f1)" "$(printf 'qwertz y" 102x32+244+282\n' | sha256sum | cut -d' ' -f1)")
        start_textedit() { :; }
        aqua_backend_maximize() { :; }
        mouse() { :; }
        sleep() { :; }
        keys() { echo "KEYS $*"; }
        snapshot_windows_and_screen() { echo "SNAPSHOT $1"; }
        check_apps() { echo 'Apps: checked'; }
        eval "$(sed -n '/^if \[\[ $mode == layout-de \]\]; then$/,/^fi$/p' "$native")"
    ) 2>&1
    status=$?
    set -e
    echo "status=$status"
}
after_text=$'\nSNAPSHOT deadline\nApps: checked\n'
for backend in winit drm; do
    for size in 1280x800 2560x1600; do
        out=$(typed_text "$backend" "$size" 'qwertz y"')
        [[ $out == *$'\nPASS text layout-de'"$after_text"*$'\nstatus=0' && $out != *FAIL* ]] || fail "the right text, $backend $size: $out"
        for report in 0 1; do
            out=$(SUGARPLUM_HARNESS_PIXEL_REPORT=$report typed_text "$backend" "$size" 'qwerty z@')
            [[ $out == *$'\nFAIL text layout-de'"$after_text"*$'\nstatus=1' && $out != *PASS* ]] || fail "a wrong text, $backend $size, report $report: $out"
        done
    done
    # The picture of the last run is still there, and must not count for one that cannot be taken.
    typed_text "$backend" 1280x800 'qwertz y"' > /dev/null
    out=$(typed_text "$backend" 1280x800 '')
    [[ $out == *$'\nFAIL text layout-de'"$after_text"*$'\nstatus=1' && $out != *PASS* ]] || fail "no screenshot, $backend: $out"
done
[[ $out == 'KEYS '*' 42 3 -3 -42 57 -57'$'\n'* ]] || fail "layout-de leaves the caret in the checked region: $out"
# The other modes expect the layout they were given, if it is one of the two, and keep their exit status.
use_layout textedit-windows
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=layout:none' && $(layout_status 0) == 0 ]] || fail "no layout in textedit-windows: $(result)"
{ text_log; letters 300 qwertyuiop; } > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "US by default: $(result)"
use_layout textedit-windows de
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=layout:qwertyuiop' ]] || fail "US for de: $(result)"
use_layout textedit-windows fr
[[ $(layout) == 'APPLE_SKYLIGHT_LAYOUT app=textedit pid=300 letters=qwertyuiop expected=none' ]] || fail "a layout that is not checked: $(layout)"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "a layout that is not checked: $(result)"
unset apple_skylight_expected_letters
use_mode paired
{ base_log; text_log; } > "$logs/windowserver.log"
mv "$logs/aw-deadline.json" "$logs/aw-both-ready.json"
list "$logs/aw-deadline.json" 200 100 true 232 321
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "both apps: $(menu_result)"
[[ $(window calculator) == *' app=calculator visible=yes '*' wid=100 '* && $(window textedit@both-ready) == *' app=textedit visible=yes '*' wid=106 '* ]] || fail 'the window lines of both apps'
# A later list with TextEdit's window gone does not count, but the list of when both were ready must have it.
list "$logs/aw-later.json" 300 106 false 601 491
[[ $(menu_result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "TextEdit's closed window: $(menu_result)"
rm "$logs/aw-later.json" "$logs/aw-both-ready.json"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=textedit:not-visible,textedit:not-drawn' ]] || fail "no list of when both were ready: $(result)"
base_log > "$logs/windowserver.log"
[[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=textedit:no-connection,textedit:not-visible,textedit:not-drawn' ]] || fail "TextEdit off the relay: $(result)"
if python3 -I "$here/sugarplum-vm-apple-skylight.py" result "$logs/windowserver.log" "$logs" --app preview > /dev/null 2>&1; then fail 'an unknown app was accepted'; fi

# Dock: its window is one at level 20, not the desktop picture behind everything, and of several the one it draws.
(
    mode=dock apps=(dock) windows_up=1 logs=$tmp/dock-logs
    mkdir "$logs"
    python3 -I - "$logs/aw-dock.json" <<'PY'
import json, sys
def window(number, level, onscreen=True):
    return {"number": number, "owner_pid": 91, "level": level, "title": "", "onscreen": onscreen, "ordered_in": onscreen,
            "bounds": {"x": 0, "y": 0, "w": 1280, "h": 800}}
windows = [window(103, 20), window(102, 20), window(101, 20, False), window(100, -2147483624, False)]
json.dump({"count": len(windows), "windows": windows}, open(sys.argv[1], "w"))
PY
    dock_log() {
        echo 'INFO x: Mach connection pid=91 cid=65538 bundle=com.apple.dock flags=0'
        for wid; do
            echo "INFO x: window flushed pid=91 wid=$wid pos=(0,0) size=1280x800 seq=1"
            echo "DEBUG x: texture upload pid=91 wid=$wid width=1280"
        done
    }
    dock_log 100 102 > "$logs/windowserver.log"
    [[ $(window dock) == 'APPLE_SKYLIGHT_WINDOW app=dock visible=yes drawn=yes frames=1 wid=102 size=1280x800 ordered_in=yes onscreen=yes' ]] || fail "Dock's window: $(window dock)"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "a good Dock run: $(result)"
    dock_log 100 > "$logs/windowserver.log"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=not-drawn' ]] || fail "only the desktop picture drawn: $(result)"
)

# SystemUIServer and ControlCenter: the window is a status item, not a larger one at another level.
for name in systemuiserver controlcenter; do (
    mode=$name apps=("$name") windows_up=1 logs=$tmp/$name-logs
    mkdir "$logs"
    python3 -I - "$logs/aw-$name.json" <<'PY'
import json, sys
def window(number, level, w, h, onscreen):
    return {"number": number, "owner_pid": 95, "level": level, "title": "", "onscreen": onscreen, "ordered_in": onscreen,
            "bounds": {"x": 0, "y": 0, "w": w, "h": h}}
windows = [window(111, 25, 38, 24, True), window(112, 0, 240, 320, False)]
json.dump({"count": len(windows), "windows": windows}, open(sys.argv[1], "w"))
PY
    echo "INFO x: Mach connection pid=95 cid=65539 bundle=com.apple.$name flags=0
INFO x: window flushed pid=95 wid=111 pos=(0,0) size=38x24 seq=1
DEBUG x: texture upload pid=95 wid=111 width=38" > "$logs/windowserver.log"
    [[ $(window "$name") == "APPLE_SKYLIGHT_WINDOW app=$name visible=yes drawn=yes frames=1 wid=111 size=38x24 ordered_in=yes onscreen=yes" ]] || fail "the window of $name: $(window "$name")"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "a good run of $name: $(result)"
); done

# Finder: a line for its largest window, the desktop, and one for its browser window, which only counts where it was due.
(
    mode=finder apps=(finder) windows_up=1 browser_due=0 logs=$tmp/finder-logs
    mkdir "$logs"
    finder_list() { # LABEL [WINDOW-JSON]...: the desktop and these
        python3 -I - "$logs/aw-$1.json" "${@:2}" <<'PY'
import json, sys
def window(number, level, title, w, h, onscreen=True):
    return {"number": number, "owner_pid": 400, "level": level, "title": title, "onscreen": onscreen, "ordered_in": onscreen,
            "bounds": {"x": 0, "y": 0, "w": w, "h": h}}
windows = [window(*json.loads(a)) for a in sys.argv[2:]] + [window(101, -2147483603, None, 1280, 800)]
json.dump({"count": len(windows), "windows": windows}, open(sys.argv[1], "w"))
PY
    }
    finder_log() {
        echo 'INFO x: Mach connection pid=400 cid=65538 bundle=com.apple.finder flags=0'
        for wid; do
            echo "INFO x: window flushed pid=400 wid=$wid pos=(0,0) size=1x1 seq=1"
            echo "DEBUG x: texture upload pid=400 wid=$wid width=1"
        done
    }
    desktop='APPLE_SKYLIGHT_WINDOW app=finder role=largest visible=yes drawn=yes frames=1 wid=101 size=1280x800 ordered_in=yes onscreen=yes level=-2147483603 title=""'
    no_browser='APPLE_SKYLIGHT_WINDOW app=finder role=browser visible=no drawn=no frames=0 wid=0 size=0x0 ordered_in=no onscreen=no level=none title=""'
    # Neither the alert, the Go to Folder sheet nor a window without a title is a browser window.
    finder_list desktop '[102, 8, "", 260, 284]' '[103, 0, "Go to Folder", 429, 151]' '[104, 0, "", 900, 400]'
    finder_log 101 > "$logs/windowserver.log"
    [[ $(window finder) == "$desktop"$'\n'"$no_browser" ]] || fail "Finder without a browser window: $(window finder)"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "Finder's desktop alone, no browser due: $(result)"
    browser_due=1
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=browser-not-visible,browser-not-drawn' ]] || fail "no browser window: $(result)"
    finder_list finder '[105, 0, "FinderTest", 920, 436]'
    [[ $(window finder) == "$desktop"$'\n''APPLE_SKYLIGHT_WINDOW app=finder role=browser visible=yes drawn=no frames=0 wid=105 size=920x436 ordered_in=yes onscreen=yes level=0 title="FinderTest"' ]] \
        || fail "an undrawn browser window: $(window finder)"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=browser-not-drawn' ]] || fail "an undrawn browser window's result: $(result)"
    finder_log 101 105 > "$logs/windowserver.log"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT ok reasons=none' ]] || fail "a good Finder run: $(result)"
    # The desktop counts as well.
    finder_log 105 > "$logs/windowserver.log"
    [[ $(result) == 'APPLE_SKYLIGHT_RESULT degraded reasons=not-drawn' ]] || fail "an undrawn desktop: $(result)"

    # The report finds an app's output in the log directory itself and in one of its own, and the verdict lines close it.
    finder_log 101 105 > "$logs/windowserver.log"
    echo 'DEBUG x: mach routine=GetSessionPort id=29010 port=Service pid=400 outcome=answered' >> "$logs/windowserver.log"
    echo 'INFO x: unhandled routine=SomethingNew id=29999 port=Connection pid=400' >> "$logs/windowserver.log"
    echo 'relay says hello' > "$logs/mach-relay.log"
    echo 'finder says hello' > "$logs/app.log"
    mkdir "$logs/textedit"
    echo 'textedit says hello' > "$logs/textedit/app.log"
    app_end='Finder exited rc=124' DPREFIX=$tmp/no-such-prefix
    apple_skylight_report > /dev/null 2>&1
    printed=$(apple_skylight_verdict "$logs/windowserver.log")
    report=$(cat "$logs/apple-skylight-report.txt")
    for each in '  GetSessionPort 29010 answered x1' '(first call) unhandled routine=SomethingNew id=29999' '== how the apps ended: Finder exited rc=124' \
        'finder says hello' 'textedit says hello' 'relay says hello' '-- aw-finder.json' "$desktop"; do
        [[ $report == *"$each"* ]] || fail "the report lacks: $each"
    done
    [[ $printed == 'APPLE_SKYLIGHT_EVENTS app=finder '*$'\n''APPLE_SKYLIGHT_BACKING app=finder '*$'\n''APPLE_SKYLIGHT_LAYOUT app=finder pid=400 letters=none expected=none'$'\n''APPLE_SKYLIGHT_LATENCY '*$'\n''APPLE_SKYLIGHT_RESULT degraded reasons=unhandled:SomethingNew' \
        && $report == *"$printed" ]] || fail "the verdict lines: $printed"
)
# Which SkyLight an app loaded: Apple's from the cache passes; ours, which brings SkyLightStock, both, or none do not.
image() { apple_skylight_image_line finder "$tmp/app.log"; }
sky_line() { echo "dyld: loaded: <$1> /System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/$2"; }
other=B6B28367-511E-3573-A48B-ABB3C25BD484
{ sky_line "$apple_skylight_uuid" SkyLight; echo 'dyld: loaded: <2907CD2F-A115-34CF-BB9D-DCFEBAEE78F3> /System/Library/PrivateFrameworks/WatchdogClient.framework/Versions/A/WatchdogClient'; } > "$tmp/app.log"
[[ $(image) == "APPLE_SKYLIGHT_IMAGE app=finder skylight=apple images=SkyLight:$apple_skylight_uuid" ]] || fail "Apple's SkyLight: $(image)"
{ sky_line "$other" SkyLight; sky_line "$apple_skylight_uuid" SkyLightStock; } > "$tmp/app.log"
[[ $(image || true) == "APPLE_SKYLIGHT_IMAGE app=finder skylight=not-apple images=SkyLight:$other,SkyLightStock:$apple_skylight_uuid" ]] || fail "our SkyLight: $(image)"
if image > /dev/null; then fail 'our SkyLight passed'; fi
{ sky_line "$apple_skylight_uuid" SkyLight; sky_line "$other" SkyLight; } > "$tmp/app.log"
if image > /dev/null; then fail 'two SkyLights passed'; fi
echo 'dyld: Library not loaded' > "$tmp/app.log"
[[ $(image || true) == 'APPLE_SKYLIGHT_IMAGE app=finder skylight=none images=none' ]] || fail "no SkyLight: $(image)"
if image > /dev/null; then fail 'no SkyLight passed'; fi
use_mode calculator

# Forgetting the apps' windows removes their saved state and nothing else, and nothing at all outside the prefix.
forget() { (DPREFIX=$1; apple_skylight_forget_windows com.apple.calculator com.apple.TextEdit) 2>&1; }
prefix=$tmp/state-prefix
saved="$prefix/Users/$(id -un)/Library/Saved Application State"
mkdir -p "$prefix"
forget "$prefix" || fail 'a prefix with no saved state is an error'
mkdir -p "$saved/com.apple.calculator.savedState" "$saved/com.apple.TextEdit.savedState" "$saved/com.apple.finder.savedState"
touch "$saved/com.apple.calculator.savedState/windows.plist"
forget "$prefix" || fail 'removing the saved state failed'
[[ ! -e $saved/com.apple.calculator.savedState && ! -e $saved/com.apple.TextEdit.savedState ]] || fail 'the saved state is still there'
[[ -d $saved/com.apple.finder.savedState ]] || fail "another app's saved state was removed"
mkdir "$saved/com.apple.TextEdit.savedState"
(DPREFIX=$prefix; apple_skylight_forget_windows com.apple.finder) || fail "removing Finder's saved state failed"
[[ ! -e $saved/com.apple.finder.savedState && -d $saved/com.apple.TextEdit.savedState ]] || fail "Finder's saved state is still there, or TextEdit's is not"
outside=$tmp/outside
mkdir -p "$outside/com.apple.calculator.savedState" "$outside/com.apple.TextEdit.savedState"
rm -r "$saved"
ln -s "$outside" "$saved"
! forget "$prefix" > /dev/null || fail 'a saved state folder that leads out of the prefix was accepted'
[[ -d $outside/com.apple.calculator.savedState && -d $outside/com.apple.TextEdit.savedState ]] || fail 'the saved state outside the prefix was removed'
! forget '' > /dev/null || fail 'an empty DPREFIX was accepted'
! forget "$tmp/no-prefix" > /dev/null || fail 'a prefix that does not exist was accepted'

# Choosing the keyboard layout writes HIToolbox's preferences in the prefix, and nothing at all outside it.
choose() { (DPREFIX=$1; apple_skylight_keyboard_layout "$2") 2>&1; }
chosen() { python3 -I -c 'import plistlib, sys; print(plistlib.load(open(sys.argv[1], "rb"))["AppleCurrentKeyboardLayoutInputSourceID"])' "$1/com.apple.HIToolbox.plist"; }
prefix=$tmp/layout-prefix
preferences=$prefix/Users/$(id -un)/Library/Preferences
mkdir "$prefix"
choose "$prefix" de > /dev/null || fail 'a prefix without a preferences folder is an error'
[[ $(chosen "$preferences") == com.apple.keylayout.German ]] || fail "de: $(chosen "$preferences")"
[[ $(choose "$prefix" xx) == *WARNING*"'xx'"* && $(chosen "$preferences") == com.apple.keylayout.US ]] || fail "an unknown layout: $(chosen "$preferences")"
outside=$tmp/layout-outside
mkdir "$outside"
# The preferences folder itself leads out, and then a folder above it, where the rest would have to be made.
for link in "$preferences" "$prefix/Users"; do
    rm -r "$link"
    ln -s "$outside" "$link"
    ! choose "$prefix" de > /dev/null || fail "a preferences folder that leads out of the prefix was accepted (${link##*/})"
    [[ -z $(ls -A "$outside") ]] || fail "something was written outside the prefix (${link##*/})"
done
! choose '' de > /dev/null || fail 'an empty DPREFIX was accepted for the layout'
! choose "$tmp/no-prefix" de > /dev/null || fail 'a prefix that does not exist was accepted for the layout'
[[ ! -e $tmp/no-prefix ]] || fail 'a prefix was made for the layout'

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

# paired's front-window check, with the real reader and a compositor that hands out the list in $front_list.
stage=$tmp/front-stage
logs=$tmp/front-logs
mkdir -p "$stage" "$logs"
cp "$here/sugarplum-vm-window-state.py" "$here/sugarplum-vm-apple-skylight.py" "$stage/"
windowserver=$stage/windowserver
cat > "$windowserver" <<'STUB'
#!/bin/sh
# Called as: windowserver window-list socket name --timeout N
[ "$1" = window-list ] && cp "$front_list" "$front_logs/$3"
STUB
chmod +x "$windowserver"
export front_list=$tmp/front.json front_logs=$logs SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$windowserver
sleep() { :; }
aqua_snap() { echo "SNAP $2"; }
front_window() { # PID LEVEL
    printf '{"windows":[{"number":104,"owner_pid":%d,"level":%d,"tier":"below_dock","ordered_in":true},{"number":100,"owner_pid":34,"level":0,"tier":"below_dock","ordered_in":true}]}\n' "$1" "$2" > "$front_list"
}
calc_pid=12 text_pid=34 sock=unused failed_checks=0
front_window 12 0
# A window list gets a long label only as a file name; a list that cannot be fetched says so.
apple_skylight_window_list sock menu-perf-218,12-open || fail 'the window list was not saved'
[[ -s $logs/aw-menu-perf-218,12-open.json && ! -e $logs/aw-new.json ]] || fail 'the window list has the wrong name'
if front_list=$tmp/no-such-list apple_skylight_window_list sock gone > "$tmp/front.out" 2> /dev/null; then fail 'a missing window list passed'; fi
[[ $(cat "$tmp/front.out") == 'window list unavailable (gone)' && ! -e $logs/aw-gone.json ]] || fail "a missing window list: $(cat "$tmp/front.out")"
check_front a calculator > "$tmp/front.out"
[[ $(cat "$tmp/front.out") == 'PASS front a expected=calculator pid=12 wid=104' && $failed_checks == 0 ]] || fail "Calculator in front: $(cat "$tmp/front.out")"
check_front b textedit > "$tmp/front.out"
[[ $(cat "$tmp/front.out") == $'FAIL front b expected=textedit pid=12 wid=104\nSNAP front-fail-b' && $failed_checks == 1 ]] || fail "TextEdit behind: $(cat "$tmp/front.out")"
front_window 12 3
check_front c textedit > "$tmp/front.out"
[[ $(cat "$tmp/front.out") == 'PASS front c expected=textedit pid=34 wid=100' && $failed_checks == 1 ]] || fail "a panel above level 0: $(cat "$tmp/front.out")"
# A list that cannot be fetched is a failure, also when an older one with the wanted answer is there.
front_list=$tmp/no-such-list
check_front c textedit > "$tmp/front.out" 2> /dev/null
[[ $(cat "$tmp/front.out") == 'FAIL front c expected=textedit pid=none wid=none'* && $failed_checks == 2 ]] || fail "no list: $(cat "$tmp/front.out")"
# The menu check, on the list its snapshot saved.
base_log | sed 's/pid=200/pid=12/' > "$logs/windowserver.log"
snapshot_windows_and_screen() { menu_list "aw-$1.json" 12 101 "$menu_onscreen"; }
menu_onscreen=true failed_checks=0
check_menu m yes > "$tmp/front.out"
[[ $(cat "$tmp/front.out") == *$'\nPASS menu m expected=yes' && $failed_checks == 0 ]] || fail "an open menu: $(cat "$tmp/front.out")"
check_menu m no > "$tmp/front.out"
[[ $(cat "$tmp/front.out") == *$'\nFAIL menu m expected=no' && $failed_checks == 1 ]] || fail "a menu that stayed open: $(cat "$tmp/front.out")"
snapshot_windows_and_screen() { :; }
for expected in yes no; do
    failed_checks=0
    check_menu unsaved "$expected" > "$tmp/front.out"
    [[ $(cat "$tmp/front.out") == *"FAIL menu unsaved expected=$expected" && $failed_checks == 1 ]] || fail "no menu list, $expected: $(cat "$tmp/front.out")"
done
unset -f sleep aqua_snap snapshot_windows_and_screen
unset front_list front_logs SUGARPLUM_HARNESS_WINDOWSERVER_BIN
# A failed check makes the run fail at its end.
grep -A3 '^if ((failed_checks)); then' "$native" | grep -q 'exit 1' || fail 'the runner does not fail on a failed check'
# The list client refuses a name over 23 bytes, so `aw-<label>.json` leaves 15 for the label.
labels=$(sed -nE 's/^ *(check_front|check_menu) ([a-z-]+) .*/\2/p' "$native")
[[ $(wc -l <<< "$labels") -ge 7 ]] || fail "did not find the runner's list labels: $labels"
while read -r label; do ((${#label} <= 15)) || fail "the list label $label is too long"; done <<< "$labels"
# TextEdit autosaves unsaved text when it is deactivated, and fails (#105): the runner undoes the typing right before the
# first switch to Calculator, and does not switch any more once it has typed again (the caps-lock step).
paired_steps=$(sed -n '/^# --- paired/,$p' "$native")
[[ $(grep -B1 -m1 '^raise_calculator$' <<< "$paired_steps" | head -1) == 'keys 125 44 -44 -125' ]] || fail 'the runner raises Calculator over unsaved text in TextEdit'
if sed '1,/^check_front caps-lock /d' <<< "$paired_steps" | grep -q raise_calculator; then fail 'the runner raises Calculator after the last typing in TextEdit'; fi
[[ $(grep -c '^raise_calculator$' <<< "$paired_steps") == 2 ]] || fail 'the paired steps were not found in the runner'
# Both apps run with Apple's SkyLight in their image list and with the readback library, in every mode.
[[ $(grep -c '^launch_readback=1$' "$native") == 1 && $(grep -c 'launch_readback=' "$native") == 1 ]] || fail 'the native runner turns the readback library off somewhere'
[[ $(grep -E '^    start_ready (calculator|textedit) ' "$native" | grep -c ':\$apple_skylight" ') == 2 && $(grep -c 'start_ready [ct]' "$native") == 2 ]] || fail "the native runner starts an app without Apple's SkyLight"
# textedit-windows stops KDE from taking Cmd+T on winit, and cleanup() gives the shortcuts back on every exit path.
grep -B1 '^        block_kde_shortcuts true' "$native" | grep -q 'kde_shortcuts_need_restore=1' || fail 'the runner blocks the KDE shortcuts before it notes that it must restore them'
sed -n '/^cleanup() {/,/^}/p' "$native" | grep -q 'restore_kde_shortcuts' || fail 'the runner does not restore the KDE shortcuts in cleanup()'

# --- 4. the memory entry runner with a fake darling -----------------------------------------------------------------
home=$tmp/home
fake_stage=$home/sugarplum-work/stage
bin=$tmp/bin
mkdir -p "$fake_stage" "$home/sugarplum-work/logs" "$bin"
cp "$here/sugarplum-vm-thermal.sh" "$here/sugarplum-vm-binaries.sh" "$fake_stage/"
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
