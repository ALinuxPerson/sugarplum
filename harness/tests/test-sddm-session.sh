#!/usr/bin/env bash
# Offline checks (run on the Mac) of the SDDM session files: bash -n and shellcheck, the desktop file keys, and
# sugarplum-session.sh against a fake windowserver and a fake darling on PATH in a temp work dir
# (SUGARPLUM_HARNESS_WORK, SUGARPLUM_HARNESS_WINDOWSERVER_BIN, DPREFIX). macOS notes: the scripts use /usr/bin/env bash (the
# system /bin/bash is 3.2; Homebrew bash 5 is used when first on PATH, and the launcher also runs under 3.2),
# BSD tools only, and GNU timeout or gtimeout (coreutils) is shimmed onto PATH as `timeout` when missing.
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
cat > "$tmp/work/stage/sugarplum-vm-desktop.sh" <<'STUB'
#!/usr/bin/env bash
[[ -d $1 && $2 == "$SUGARPLUM_HARNESS_WORK/session/windowserver.sock" ]] || exit 1
kill -0 "$3" || exit 1
echo "$3" > "$FAKE_OUT/desktop"
echo "${SUGARPLUM_HARNESS_OS_LOG_DEBUG-unset}" > "$FAKE_OUT/oslog"
trap 'echo stopped > "$FAKE_OUT/stopped"; exit 0' TERM
while :; do sleep .1; done
STUB
if ! command -v timeout >/dev/null; then
    command -v gtimeout >/dev/null || fail 'need timeout or gtimeout'
    printf '#!/bin/sh\nexec gtimeout "$@"\n' > "$tmp/bin/timeout"
fi
cat > "$tmp/bin/darling" <<'STUB'
#!/bin/sh
echo "darling $* DPREFIX=$DPREFIX" >> "$FAKE_OUT/darling"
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
    echo "ARGS=$*"
} > "$FAKE_OUT/ws.env"
sock=
while [ $# -gt 0 ]; do [ "$1" = --socket ] && sock=$2; shift; done
: > "$sock"
[ "${FAKE_MODE:-}" = wait ] || exit "${FAKE_STATUS:-3}"
trap 'echo term > "$FAKE_OUT/term"; exit 7' TERM
echo up > "$FAKE_OUT/up"
while :; do sleep 0.1; done
STUB
chmod +x "$tmp/bin/"* "$tmp/ws"
export PATH=$tmp/bin:$PATH FAKE_OUT=$tmp/out
export SUGARPLUM_HARNESS_WORK=$tmp/work SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$tmp/ws DPREFIX=$tmp/prefix
export DISPLAY=:9 WAYLAND_DISPLAY=wayland-9 XDG_SESSION_ID=42 XDG_VTNR=3 XDG_SESSION_TYPE=wayland XDG_SEAT=seat0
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
echo 'test-sddm-session: all checks passed'
