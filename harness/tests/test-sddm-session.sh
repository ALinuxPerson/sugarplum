#!/usr/bin/env bash
# Offline checks (run on the Mac) of the SDDM session files: bash -n and shellcheck, the desktop file keys, and
# sugarplum-session.sh against a fake windowserver and a fake darling on PATH in a temp work dir
# (SUGARPLUM_HARNESS_WORK, SUGARPLUM_HARNESS_WINDOWSERVER_BIN, DPREFIX), and sugarplum-vm-desktop.sh with the real scripts it
# sources, a fake stage and a fake darling. Needs Bash 5. macOS notes: the scripts use /usr/bin/env bash (the
# system /bin/bash is 3.2; Homebrew bash 5 is used when first on PATH, and the launcher also runs under 3.2),
# BSD tools only, and GNU timeout or gtimeout (coreutils) is shimmed onto PATH as `timeout` when missing.
# shellcheck disable=SC2016,SC2030,SC2031,SC2034,SC2154,SC2329 # literal text of the runner, and variables and stubs its lines read
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
cleanup() { [[ -z ${pid:-} ]] || kill "$pid" 2>/dev/null || true; rm -rf "$tmp"; }
trap cleanup EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }

scripts=("$here/../session/sugarplum-session.sh" "$here/sugarplum-vm-session-app.sh" "$here/sugarplum-vm-sddm-session.sh"
         "$here/sugarplum-vm-desktop.sh" "$here/sugarplum-vm-desktop-test.sh" "$here/sugarplum-vm-dock-setup.sh" "$here/test-sddm-session.sh")
for f in "${scripts[@]}"; do
    bash -n "$f"
done
echo 'bash -n ok'
if command -v shellcheck >/dev/null; then
    shellcheck -x -e SC1091 "${scripts[@]}"
    echo 'shellcheck clean'
else
    echo 'shellcheck not installed; skipped'
fi

desktop=$here/../session/sddm/sugarplum.desktop
for want in 'Name=Sugarplum' 'Exec=/usr/local/bin/sugarplum-session' 'TryExec=/usr/local/bin/sugarplum-session' \
    'DesktopNames=sugarplum' 'Type=Application' '[Desktop Entry]'; do
    grep -qxF -- "$want" "$desktop" || fail "desktop file lacks '$want'"
done
grep -q '^Comment=.' "$desktop" || fail 'desktop file lacks Comment'
conf=$here/../session/sddm/sugarplum-sddm.conf
grep -qxF '[Users]' "$conf" || fail 'conf lacks [Users]'
grep -qxF 'ReuseSession=false' "$conf" || fail 'conf lacks ReuseSession=false'
grep -q '^#' "$conf" || fail 'conf lacks an explanatory comment'
auto=$here/../session/sddm/sugarplum-autologin.conf
for want in '[Autologin]' 'User=@VM_USER@' 'Session=plasma' 'Relogin=false'; do
    grep -qxF -- "$want" "$auto" || fail "autologin conf lacks '$want'"
done
[[ $(sed 's/@VM_USER@/someone/' "$auto" | sed -n 's/^User=//p') == someone ]] || fail 'autologin user is not substituted'
echo 'desktop file and conf ok'

mkdir "$tmp/bin" "$tmp/work" "$tmp/out" "$tmp/work/stage"
cp "$here/sugarplum-vm-relay.sh" "$tmp/work/stage/"
printf '#!/bin/sh\n' > "$tmp/work/stage/sugarplum-mach-relay"
# Installs the relay, as the real one does, before it says that it is up.
cat > "$tmp/work/stage/sugarplum-vm-desktop.sh" <<'STUB'
#!/usr/bin/env bash
[[ -d $1 && $2 == "$SUGARPLUM_HARNESS_WORK/session/windowserver.sock" ]] || exit 1
kill -0 "$3" || exit 1
echo "$4" > "$FAKE_OUT/desktop-layout"
stage=$SUGARPLUM_HARNESS_WORK/stage work=$SUGARPLUM_HARNESS_WORK
source "$stage/sugarplum-vm-relay.sh"
relay_install "$DPREFIX" "$2" "$1/mach-relay.log" /A/One
echo 'launchd says hello' > "$DPREFIX$relay_errlog"
echo "${SUGARPLUM_HARNESS_OS_LOG_DEBUG-unset}" > "$FAKE_OUT/oslog"
trap 'echo stopped > "$FAKE_OUT/stopped"; exit 0' TERM
echo "$3" > "$FAKE_OUT/desktop"
while :; do sleep .1; done
STUB
if ! command -v timeout >/dev/null; then
    command -v gtimeout >/dev/null || fail 'need timeout or gtimeout'
    printf '#!/bin/sh\nexec gtimeout "$@"\n' > "$tmp/bin/timeout"
fi
cat > "$tmp/bin/darling" <<'STUB'
#!/bin/sh
echo "darling $* DPREFIX=$DPREFIX" >> "$FAKE_OUT/darling"
# The relay's job must still be there while Darling runs.
if [ -e "$DPREFIX/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist" ]; then echo yes; else echo no; fi > "$FAKE_OUT/relay-at-shutdown"
exit "${FAKE_SHUTDOWN_STATUS:-0}"
STUB
cat > "$tmp/ws" <<'STUB'
#!/bin/sh
# Fake sugarplum-windowserver: records its environment and arguments, then exits or waits for SIGTERM.
{
    echo "LIBSEAT_BACKEND=${LIBSEAT_BACKEND:-unset}"
    echo "DISPLAY=${DISPLAY-unset}"
    echo "WAYLAND_DISPLAY=${WAYLAND_DISPLAY-unset}"
    echo "LOG_FILE=${SUGARPLUM_WINDOWSERVER_LOG_FILE:-unset}"
    echo "SUGARPLUM_LOG=${SUGARPLUM_LOG:-unset}"
    echo "LAYOUT=${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT-unset}"
    echo "ARGS=$*"
} > "$FAKE_OUT/ws.env"
sock=
while [ $# -gt 0 ]; do [ "$1" = --socket ] && sock=$2; shift; done
: > "$sock"
# FAKE_MODE=ready: exit once the desktop clients are up. FAKE_MODE=wait: stay until SIGTERM.
if [ "${FAKE_MODE:-}" = ready ]; then while [ ! -s "$FAKE_OUT/desktop" ]; do sleep 0.1; done; fi
[ "${FAKE_MODE:-}" = wait ] || exit "${FAKE_STATUS:-3}"
trap 'echo term > "$FAKE_OUT/term"; exit 7' TERM
echo up > "$FAKE_OUT/up"
while :; do sleep 0.1; done
STUB
chmod +x "$tmp/bin/"* "$tmp/ws"
export PATH=$tmp/bin:$PATH FAKE_OUT=$tmp/out
export SUGARPLUM_HARNESS_WORK=$tmp/work SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$tmp/ws DPREFIX=$tmp/prefix
export DISPLAY=:9 WAYLAND_DISPLAY=wayland-9 XDG_SESSION_ID=42 XDG_VTNR=3 XDG_SESSION_TYPE=wayland XDG_SEAT=seat0
unset SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT XKB_DEFAULT_LAYOUT XKB_DEFAULT_VARIANT
launcher=$here/../session/sugarplum-session.sh
work=$tmp/work

# 1. The fake exits with status 3 right away.
status=0
FAKE_STATUS=3 bash "$launcher" || status=$?
[[ $status == 3 ]] || fail "launcher returned $status, expected 3"
cur=$work/session/current
[[ -L $cur ]] || fail 'session/current is not a symlink'
logdir=$(readlink "$cur")
case $logdir in "$work"/logs/session-*) ;; *) fail "unexpected log dir $logdir" ;; esac
env_file=$tmp/out/ws.env
grep -qx 'LIBSEAT_BACKEND=logind' "$env_file" || fail 'LIBSEAT_BACKEND not logind'
grep -qx 'DISPLAY=unset' "$env_file" || fail 'DISPLAY not unset'
grep -qx 'WAYLAND_DISPLAY=unset' "$env_file" || fail 'WAYLAND_DISPLAY not unset'
grep -qx "LOG_FILE=$logdir/windowserver.log" "$env_file" || fail 'SUGARPLUM_WINDOWSERVER_LOG_FILE wrong'
grep -qx 'SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug' "$env_file" || fail 'SUGARPLUM_LOG wrong'
grep -qx "ARGS=--backend drm --socket $work/session/windowserver.sock --width 1280 --height 800 --screenshot-dir $logdir" "$env_file" \
    || fail "arguments wrong: $(grep ^ARGS "$env_file")"
for want in 'session start' 'XDG_SESSION_ID=42 XDG_VTNR=3 XDG_SESSION_TYPE=wayland XDG_SEAT=seat0' 'command: ' \
    'windowserver pid=' 'windowserver exited status=3' 'cleanup: darling shutdown' 'cleanup: removed' 'session end status=3'; do
    grep -qF -- "$want" "$logdir/session.log" || fail "session.log lacks '$want'"
done
grep -Eq '^[0-9]{4}-[0-9]{2}-[0-9]{2} [0-9:]{8} ' "$logdir/session.log" || fail 'session.log lacks timestamps'
grep -qx "darling shutdown DPREFIX=$tmp/prefix" "$tmp/out/darling" || fail 'darling shutdown not run for DPREFIX'
[[ ! -e $work/session/windowserver.sock ]] || fail 'socket not removed'
echo 'exit status, environment, arguments, log, symlink and cleanup ok'

# 2. SIGTERM is forwarded and the fake's status is returned. A stale socket is removed first.
rm -f "$tmp/out/darling" "$tmp/out/term" "$tmp/out/up" "$tmp/out/desktop" "$tmp/out/stopped"
: > "$work/session/windowserver.sock"
env -u SUGARPLUM_HARNESS_OS_LOG_DEBUG FAKE_MODE=wait bash "$launcher" &
pid=$!
for _ in $(seq 1 100); do [[ -f $tmp/out/up && -s $tmp/out/desktop && -s $tmp/out/oslog ]] && break; sleep 0.1; done
[[ -f $tmp/out/up ]] || fail 'fake windowserver did not start'
[[ $(cat "$tmp/out/oslog") == unset ]] || fail "debug os_log switch set without the flag file: $(cat "$tmp/out/oslog")"
cmp "$tmp/out/desktop" "$work/session/windowserver.pid" || fail 'wrong desktop compositor'
kill -TERM "$pid"
status=0
wait "$pid" || status=$?
pid=
[[ $status == 7 ]] || fail "launcher returned $status after SIGTERM, expected 7"
[[ -f $tmp/out/term ]] || fail 'SIGTERM was not forwarded'
[[ -f $tmp/out/darling ]] || fail 'darling shutdown not run after SIGTERM'
[[ ! -e $work/session/windowserver.sock ]] || fail 'socket not removed after SIGTERM'
grep -qF 'received SIGTERM' "$work/session/current/session.log" || fail 'forwarding not logged'
[[ -f $tmp/out/stopped ]] || fail 'desktop supervisor did not stop'
echo 'desktop lifecycle and SIGTERM forwarding ok'

# 2b. The os-log-debug file turns the debug os_log switch on for the desktop clients, and its absence turns it off.
for flag in on off; do
    rm -f "$tmp/out/term" "$tmp/out/up" "$tmp/out/desktop" "$tmp/out/stopped" "$tmp/out/oslog"
    if [[ $flag == on ]]; then : > "$work/session/os-log-debug"; else rm -f "$work/session/os-log-debug"; fi
    # A value inherited from outside never counts: only the file does.
    outside=1
    if [[ $flag == on ]]; then outside=0; fi
    env SUGARPLUM_HARNESS_OS_LOG_DEBUG="$outside" FAKE_MODE=wait bash "$launcher" &
    pid=$!
    for _ in $(seq 1 100); do [[ -f $tmp/out/up && -s $tmp/out/oslog ]] && break; sleep 0.1; done
    [[ $(cat "$tmp/out/oslog") == $([[ $flag == on ]] && echo 1 || echo unset) ]] || fail "os log switch $flag: got $(cat "$tmp/out/oslog")"
    kill -TERM "$pid"
    wait "$pid" || true
    pid=
done
rm -f "$work/session/os-log-debug"
echo 'debug os_log switch reaches the desktop clients through the flag file ok'

# 2c. The compositor and the desktop clients get the same keyboard layout, by the compositor's own rules: the runner's file,
# SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT, the XKB variables, us.
layout_of() { # SHELL FILE-CONTENT [NAME=VALUE]...: the layout both got, or what each got
    local shell=$1 file=$2 ws desktop
    shift 2
    rm -f "$tmp/out/desktop" "$tmp/out/desktop-layout" "$tmp/out/ws.env" "$work/session/keyboard-layout"
    if [[ -n $file ]]; then printf '%s\n' "$file" > "$work/session/keyboard-layout"; fi
    env FAKE_MODE=ready FAKE_STATUS=0 "$@" "$shell" "$launcher" || echo "status $?"
    ws=$(sed -n 's/^LAYOUT=//p' "$tmp/out/ws.env" 2>/dev/null) || true
    desktop=$(cat "$tmp/out/desktop-layout" 2>/dev/null) || true
    if [[ $ws == "$desktop" ]]; then printf '%s' "$ws"; else echo "compositor=$ws desktop=$desktop"; fi
}
shells=(bash)
if [[ -x /bin/bash && $(uname -s) == Darwin ]]; then shells+=(/bin/bash); fi # 3.2
want_layout() { # WANTED FILE-CONTENT [NAME=VALUE]...
    local want=$1 shell got
    shift
    for shell in "${shells[@]}"; do
        got=$(layout_of "$shell" "$@")
        [[ $got == "$want" ]] || fail "the layout under $shell with file '$1' and ${*:2}: got '$got', expected '$want'"
    done
}
want_layout us ''
grep -qF ' keyboard layout=us' "$cur/session.log" || fail 'the layout is not in session.log'
want_layout de de SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=fr XKB_DEFAULT_LAYOUT=es
want_layout fr '' 'SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT= fr , de' XKB_DEFAULT_LAYOUT=es
want_layout de:nodeadkeys ' ' 'SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT= ' XKB_DEFAULT_LAYOUT=de,us XKB_DEFAULT_VARIANT=nodeadkeys,
want_layout es '' XKB_DEFAULT_LAYOUT=es,us 'XKB_DEFAULT_VARIANT= '
want_layout us '' XKB_DEFAULT_LAYOUT= XKB_DEFAULT_VARIANT=dvorak
# No first entry: the compositor would refuse it, so nothing starts.
want_layout 'status 1' ,de
rm -f "$work/session/keyboard-layout"
echo 'keyboard layout ok'

# 2d. The relay is gone from the prefix after every session, once Darling has shut down, and its launchd output is kept.
relay_gone() { # LABEL
    local left
    [[ $(cat "$tmp/out/relay-at-shutdown") == yes ]] || fail "$1: the relay was removed before Darling had shut down, or never installed"
    left=$(find "$tmp/prefix" -name '*mach-relay*' ! -name '*.stderr')
    [[ -z $left ]] || fail "$1: the session left $left"
    [[ $(cat "$cur/relay-launchd.log") == 'launchd says hello' ]] || fail "$1: the relay's launchd output was not kept"
}
session_status() { # NAME=VALUE...: run a session in the mode given there and print its status
    local status=0
    rm -f "$tmp/out/desktop" "$tmp/out/relay-at-shutdown"
    env "$@" bash "$launcher" || status=$?
    echo "$status"
}
[[ $(session_status FAKE_MODE=ready FAKE_STATUS=0) == 0 ]] || fail 'a normal exit lost its status'
relay_gone 'normal exit'
[[ $(session_status FAKE_MODE=ready FAKE_STATUS=4 FAKE_SHUTDOWN_STATUS=9) == 4 ]] || fail 'a failed shutdown replaced the status'
relay_gone 'failed shutdown'
rm -f "$tmp/out/desktop" "$tmp/out/relay-at-shutdown"
env FAKE_MODE=wait bash "$launcher" &
pid=$!
for _ in $(seq 1 100); do [[ -s $tmp/out/desktop ]] && break; sleep 0.1; done
kill -TERM "$pid"
status=0
wait "$pid" || status=$?
pid=
[[ $status == 7 ]] || fail "the status after SIGTERM with the relay installed: $status"
relay_gone SIGTERM
# A cleanup that cannot run does not change the status.
mv "$work/stage/sugarplum-vm-relay.sh" "$tmp/relay.sh"
[[ $(session_status FAKE_STATUS=6) == 6 ]] || fail 'a failed relay cleanup changed the status'
grep -q 'cleanup: Mach relay removal status=1' "$cur/session.log" || fail 'a failed relay cleanup is not logged'
mv "$tmp/relay.sh" "$work/stage/sugarplum-vm-relay.sh"
echo 'relay cleanup ok'

# 3. A live windowserver owning the pid file makes the launcher refuse.
sleep 30 &
pid=$!
echo "$pid" > "$work/session/windowserver.pid"
status=0
bash "$launcher" 2> "$tmp/refuse.err" || status=$?
[[ $status == 1 ]] || fail "launcher did not refuse (status $status)"
grep -q 'already running' "$tmp/refuse.err" || fail 'no refusal message'
kill "$pid"
pid=
echo 'refusal ok'

# 4. The launcher also runs under the system bash 3.2 on macOS.
if [[ -x /bin/bash && $(uname -s) == Darwin ]]; then
    rm -f "$work/session/windowserver.pid"
    status=0
    FAKE_STATUS=5 /bin/bash "$launcher" || status=$?
    [[ $status == 5 ]] || fail "launcher under /bin/bash returned $status"
    echo 'launcher ok under /bin/bash'
fi
# A successful compositor exit must not mask a failed prefix shutdown.
status=0
FAKE_STATUS=0 FAKE_SHUTDOWN_STATUS=9 bash "$launcher" || status=$?
[[ $status == 9 ]] || fail "launcher masked shutdown status ($status)"
grep -qF 'darling shutdown status=9' "$cur/session.log" || fail 'shutdown status missing'

# 5. The desktop clients' script: the layout and the relay are in the prefix when Darling boots, no client starts before the
# relay serves, and a relay that does not start ends the session.
desk=$tmp/desk
dwork=$desk/sugarplum-work
dstage=$dwork/stage
dprefix=$dwork/prefix-apple-desktop
dlogs=$desk/logs
selection_dir=$dstage/dist/experiments/big-sur-cache
mkdir -p "$selection_dir" "$dwork/secrets" "$dprefix/usr/local/libexec" "$desk/bin" "$desk/no-sleep"
cp "$here"/sugarplum-vm-{desktop,apps,os-log,trace,relay,apple-skylight,dock-setup}.sh "$here/sugarplum-vm-keyboard-layout.py" "$dstage/"
printf '#!/bin/sh\n' | tee "$dstage/sugarplum-mach-relay" > "$dprefix/usr/local/libexec/sugarplum-runningboardd"
printf '/A/One\n/B/Two\n' > "$selection_dir/calculator-boundary-selection.txt"
echo /F/Finder > "$dstage/finder-images.txt"
echo /D/Dock > "$dstage/dock-images.txt"
printf '%064d' 0 > "$dwork/secrets/dsmos-key"
printf '#!/bin/sh\n' > "$desk/no-sleep/sleep"
# Records what it is asked to do, with what is there at that moment. The relay serves a while after the boot.
cat > "$desk/bin/darling" <<'STUB'
#!/usr/bin/env bash
relay=$DPREFIX/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist
layout=$(echo "$DPREFIX"/Users/*/Library/Preferences/com.apple.HIToolbox.plist)
case "$*" in
    'shell uname -a')
        echo "boot relay=$([[ -s $relay ]] && echo yes) layout=$([[ -s $layout ]] && echo yes)" >> "$DESK_OUT/steps"
        if [[ -z ${DESK_NO_RELAY:-} ]]; then (sleep 1; echo 'serving a service port' > "$DESK_OUT/mach-relay.log") > /dev/null 2>&1 & fi ;;
    'shell sw_vers') printf 'BuildVersion:\t20G1443\n' ;;
    'shell /usr/bin/env '*)
        for arg; do case $arg in */Contents/MacOS/*) name=${arg##*/} ;; esac; done
        printf '%s\n' "${@:3}" > "$DESK_OUT/$name.args"
        echo "client serving=$(grep -c 'serving a service port' "$DESK_OUT/mach-relay.log" 2>/dev/null)" >> "$DESK_OUT/steps" ;;
esac
STUB
chmod +x "$desk/bin/darling" "$desk/no-sleep/sleep"
# Bound by its name alone, since the whole path can be too long for a socket.
(cd "$desk" && python3 -I -c 'import socket; socket.socket(socket.AF_UNIX).bind("ws.sock")')
run_desktop() { # NAME=VALUE...: the output is in $desk/out, the status in $desktop_status; $compositor says if that still runs
    rm -rf "$dlogs"
    mkdir "$dlogs"
    sleep 60 &
    pid=$!
    desktop_status=0
    env HOME="$desk" DPREFIX="$dprefix" DESK_OUT="$dlogs" PATH="$desk/bin:$PATH" "$@" \
        bash "$dstage/sugarplum-vm-desktop.sh" "$dlogs" "$desk/ws.sock" "$pid" de > "$desk/out" 2>&1 || desktop_status=$?
    compositor=stopped
    if [[ $(ps -o stat= -p "$pid" || true) == [!Z]* ]]; then compositor=up; kill "$pid"; fi
    wait "$pid" 2>/dev/null || true
    pid=
}
run_desktop
[[ $desktop_status == 0 && $compositor == up ]] || fail "the desktop script failed: $(cat "$desk/out")"
[[ $(cat "$dlogs/steps") == $'boot relay=yes layout=yes\nclient serving=1\nclient serving=1' ]] || fail "the order of the desktop's steps: $(cat "$dlogs/steps")"
grep -q '^KEYBOARD_LAYOUT layout=de source=com.apple.keylayout.German$' "$desk/out" || fail "the apps' layout is not the one given: $(cat "$desk/out")"
[[ $(sed -n 's/^export DARLING_DYLD_CACHE_PROBE_IMAGE=//p' "$dprefix/usr/local/libexec/sugarplum-mach-relay.sh") == /A/One:/B/Two ]] || fail "the relay does not get launchservicesd's images"
python3 -I - "$dprefix/System/Library/LaunchDaemons/org.sugarplum.mach-relay.plist" "$desk/ws.sock" "$dlogs/mach-relay.log" <<'PY' || fail "the relay's job has the wrong socket or log"
import plistlib, sys
env = plistlib.load(open(sys.argv[1], "rb"))["EnvironmentVariables"]
got = [env["SUGARPLUM_MACH_RELAY_SOCKET"], env["SUGARPLUM_MACH_RELAY_LOG_FILE"]]
sys.exit(got != ["/Volumes/SystemRoot" + path for path in sys.argv[2:]])
PY
run_desktop DESK_NO_RELAY=1 PATH="$desk/no-sleep:$desk/bin:$PATH"
[[ $desktop_status != 0 && $compositor == stopped ]] || fail "a relay that does not start leaves the session up (status $desktop_status)"
grep -q 'the Mach relay did not start' "$desk/out" || fail 'a relay that does not start is not reported'
[[ $(cat "$dlogs/steps") == 'boot relay=yes layout=yes' ]] || fail 'a client was started without the relay'
echo 'desktop clients ok'

# 6. The runner leaves the layout as a file for the launcher, or removes it, once finish() and the watchdog are there to
# remove it after the run. It checks the binaries once the relay serves.
runner=$here/sugarplum-vm-sddm-session.sh
layout_file() { # LAYOUT: what is in the file afterwards, which had another one before
    (
        session=$tmp/runner-session SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=$1
        mkdir -p "$session"
        echo old > "$session/keyboard-layout"
        eval "$(sed -n '/^log "watchdog started /,$p' "$runner" | sed -n '/^if \[\[ -n ${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-} \]\]; then$/,/^fi$/p')"
        cat "$session/keyboard-layout" 2>/dev/null || echo none
    )
}
[[ $(layout_file de) == de && $(layout_file '') == none ]] || fail "the runner's layout file: $(layout_file de), $(layout_file '')"
finish_run() { # [RM-STATUS]: the steps of finish() in a run with a session, and its last line
    set +o pipefail # the caller looks at the output only
    (
        set -e # as in the runner; $() turns it off
        session=$tmp/runner-session logs=$tmp/runner-logs rm_status=${1:-0} new_id=7 ended=0
        ws_logdir='' watchdog_file=$tmp/no-watchdog stock=stock before_dyld=same results=()
        mkdir -p "$session" "$logs"
        echo de > "$session/keyboard-layout"
        log() { :; }
        sleep() { :; }
        ws_alive() { return 1; }
        launcher_alive() { return 1; }
        session_exists() { ((!ended)); }
        finish_wallet_helper() { :; }
        sudo() { ended=1; echo ended; }
        restore_state_conf() { echo state.conf; }
        ensure_kde() { echo kde; }
        greeter_pids() { :; }
        dump_sessions() { :; }
        stat() { echo same; }
        rm() { echo "rm $*"; ((rm_status == 0)) || return "$rm_status"; command rm "$@"; }
        eval "$(sed -n '/^finish() {/,/^}/p' "$runner")"
        finish
    ) | grep -avE '^(SKIP|Stock)' | xargs
}
got=$(finish_run)
[[ $got == "ended state.conf kde rm -f $tmp/runner-session/keyboard-layout SDDM_SESSION_CHECK PASS" ]] || fail "finish(): $got"
[[ ! -e $tmp/runner-session/keyboard-layout ]] || fail 'finish() leaves the layout file'
got=$(finish_run 1)
[[ $got == *'keyboard-layout SDDM_SESSION_CHECK PASS' ]] || fail "finish() stops when the layout file cannot be removed: $got"
# The watchdog of a runner that is gone, with a state.conf that cannot be restored and no KDE session to return to.
(
    session=$tmp/runner-session saved=$tmp/state.conf.saved
    echo de > "$session/keyboard-layout"
    for f in "$saved" "$saved.owner" "$saved.mode"; do echo x > "$f"; done
    sudo() { echo "$*" > "$SUDO_ASKPASS"; return 1; }
    export -f sudo
    true &
    gone=$!
    wait "$gone"
    bash -c "$(sed -n "/^setsid bash -c '$/,/^' watchdog /p" "$runner" | sed '1d;$d')" watchdog "$tmp/watchdog.pid" "$gone" 0 "$saved" state.conf "$session" "$tmp/out/sudo" '' || true
    [[ $(cat "$tmp/out/sudo") == *"$saved state.conf" ]] || fail 'the watchdog does not restore state.conf'
    [[ ! -e $session/keyboard-layout ]] || fail 'the watchdog leaves the layout file'
)
[[ $(sed -n '/^step_e() {/,/^}/p' "$runner" | grep -oE 'wait_for .the Mach relay. .*relay_wait|aqua_check_binaries' | awk '{print $1}' | xargs) == 'wait_for aqua_check_binaries' ]] \
    || fail 'the runner checks the binaries before the relay serves'
echo 'runner ok'
echo 'test-sddm-session: all checks passed'
