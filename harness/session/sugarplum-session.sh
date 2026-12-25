#!/usr/bin/env bash
# SDDM Wayland session launcher. Install as /usr/local/bin/sugarplum-session (sugarplum-vm-sddm-session.sh install).
# Runs as the user inside the logind session SDDM created, with no harness environment. It starts the
# sugarplum-windowserver DRM compositor on that session's seat (LIBSEAT_BACKEND=logind) in the foreground and ends when
# the compositor exits, which returns SDDM to the greeter. Ctrl+Alt+Backspace in the compositor exits it.
# Defaults need no variables. SUGARPLUM_HARNESS_* overrides exist for the offline test (test-sddm-session.sh):
#   SUGARPLUM_HARNESS_WORK               work directory (default $HOME/sugarplum-work)
#   SUGARPLUM_HARNESS_WINDOWSERVER_BIN   compositor binary (default $work/bin/sugarplum-windowserver)
#   DPREFIX                        Darling prefix to shut down at the end (default $work/prefix-apple-desktop)
# The session has no harness environment, so the runner leaves the file $work/session/os-log-debug for
# SUGARPLUM_HARNESS_OS_LOG_DEBUG=1 (debug-level os_log in the Mac apps); the desktop clients then see the variable.
# The keyboard layout is resolved here once, for the compositor and the apps alike: the file $work/session/keyboard-layout,
# which the runner writes for a test run and removes at its end, else SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT, else
# XKB_DEFAULT_LAYOUT with XKB_DEFAULT_VARIANT, else us.
# The desktop clients install the Mach relay in the prefix. It is removed again after Darling has shut down.
# Layout: $work/logs/session-<stamp>.XXXXXX/{session.log,wayland.log,windowserver.log}, symlink $work/session/current
# pointing at it, socket $work/session/windowserver.sock, pid $work/session/windowserver.pid.
set -u
umask 077
PATH=$PATH:/usr/local/bin:/usr/bin:/bin
work=${SUGARPLUM_HARNESS_WORK:-$HOME/sugarplum-work}
bin=${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}
DPREFIX=${DPREFIX:-$work/prefix-apple-desktop}
export DPREFIX
session=$work/session
sock=$session/windowserver.sock
pidfile=$session/windowserver.pid
mkdir -p "$work/logs" "$session" || exit 1
if [[ -e $session/os-log-debug ]]; then export SUGARPLUM_HARNESS_OS_LOG_DEBUG=1; else unset SUGARPLUM_HARNESS_OS_LOG_DEBUG; fi
logdir=$(mktemp -d "$work/logs/session-$(date +%Y%m%d-%H%M%S).XXXXXX") || exit 1
log=$logdir/session.log
slog() { printf '%s %s\n' "$(date '+%Y-%m-%d %H:%M:%S')" "$*" >> "$log"; }

if [[ -s $pidfile ]] && kill -0 "$(cat "$pidfile")" 2>/dev/null; then
    slog "refusing to start: windowserver pid $(cat "$pidfile") still owns $sock"
    echo "sugarplum-session: windowserver already running (pid $(cat "$pidfile"))" >&2
    exit 1
fi
rm -f "$sock" "$pidfile"
ln -sfn "$logdir" "$session/current"

# The same rules as keyboard_layout() in crates/windowserver/src/main.rs and default_layout() in crates/models/src/env.rs.
first_entry() { # LIST: its first comma-separated entry, trimmed
    local entry=${1%%,*}
    entry=${entry#"${entry%%[![:space:]]*}"}
    printf '%s' "${entry%"${entry##*[![:space:]]}"}"
}
is_blank() { [[ $1 != *[![:space:]]* ]]; }
resolve_keyboard_layout() {
    local layout=${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-}
    if [[ -s $session/keyboard-layout ]]; then layout=$(< "$session/keyboard-layout"); fi
    if is_blank "$layout"; then
        layout=${XKB_DEFAULT_LAYOUT:-}
        if is_blank "$layout"; then
            layout=us
        elif ! is_blank "${XKB_DEFAULT_VARIANT:-}"; then
            layout=$(first_entry "$layout"):$(first_entry "$XKB_DEFAULT_VARIANT")
        fi
    fi
    first_entry "$layout"
}
keyboard_layout=$(resolve_keyboard_layout)
if [[ -z $keyboard_layout ]]; then
    # As the compositor does. An empty value would make it look elsewhere.
    slog 'refusing to start: the keyboard layout has no first entry'
    exit 1
fi

slog "session start pid=$$ user=$(id -un)"
slog "XDG_SESSION_ID=${XDG_SESSION_ID:-} XDG_VTNR=${XDG_VTNR:-} XDG_SESSION_TYPE=${XDG_SESSION_TYPE:-} XDG_SEAT=${XDG_SEAT:-}"
cmd=("$bin" --backend drm --socket "$sock" --width 1280 --height 800 --screenshot-dir "$logdir")
slog "keyboard layout=$keyboard_layout"
slog "command: env -u DISPLAY -u WAYLAND_DISPLAY LIBSEAT_BACKEND=logind SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=$keyboard_layout SUGARPLUM_WINDOWSERVER_LOG_FILE=$logdir/windowserver.log SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug ${cmd[*]}"

ws_pid=
killer=
# shellcheck disable=SC2329  # invoked through trap
forward() {
    slog "received SIG$1, forwarding to windowserver pid=${ws_pid:-none}"
    if [[ -n $ws_pid ]]; then
        kill -TERM "$ws_pid" 2>/dev/null || true
        if [[ -z $killer ]]; then
            ( sleep 8; kill -KILL "$ws_pid" 2>/dev/null ) &
            killer=$!
        fi
    fi
}
trap 'forward TERM' TERM
trap 'forward HUP' HUP
trap 'forward INT' INT

env -u DISPLAY -u WAYLAND_DISPLAY LIBSEAT_BACKEND=logind SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT="$keyboard_layout" \
    SUGARPLUM_WINDOWSERVER_LOG_FILE="$logdir/windowserver.log" SUGARPLUM_LOG=info,sugarplum_windowserver=debug,sugarplum_windowserver_base=debug \
    "${cmd[@]}" > "$logdir/wayland.log" 2>&1 &
ws_pid=$!
echo "$ws_pid" > "$pidfile"
slog "windowserver pid=$ws_pid"
# The compositor owns the session lifetime. Start both clients on its socket.
bash "$work/stage/sugarplum-vm-desktop.sh" "$logdir" "$sock" "$ws_pid" "$keyboard_layout" >> "$log" 2>&1 &
desktop=$!
rc=0
while :; do
    wait "$ws_pid"
    rc=$?
    kill -0 "$ws_pid" 2>/dev/null || break
done
slog "windowserver exited status=$rc"
if [[ -n $killer ]]; then
    kill "$killer" 2>/dev/null || true
    wait "$killer" 2>/dev/null || true
fi
trap '' TERM HUP INT
kill -TERM "$desktop" 2>/dev/null || true
wait "$desktop" 2>/dev/null || true
slog "cleanup: darling shutdown (DPREFIX=$DPREFIX)"
timeout -k 2 10 darling shutdown </dev/null >> "$log" 2>&1
shutdown_rc=$?
slog "cleanup: darling shutdown status=$shutdown_rc"
if [[ $rc == 0 ]]; then rc=$shutdown_rc; fi
# A later boot of the prefix must not load a relay job that points at this session's socket. It does not change the status.
# shellcheck disable=SC2154 # relay_errlog comes from sugarplum-vm-relay.sh
(
    # shellcheck source=/dev/null
    source "$work/stage/sugarplum-vm-relay.sh" || exit 1
    if [[ -f $DPREFIX$relay_errlog ]]; then cp -f "$DPREFIX$relay_errlog" "$logdir/relay-launchd.log"; fi
    relay_uninstall "$DPREFIX"
) >> "$log" 2>&1
slog "cleanup: Mach relay removal status=$?"
# Only remove backing files for windows observed by this session.
while read -r owner wid; do
    file=/tmp/sugarplum/surfaces/$owner-$wid.shm
    if [[ -f $file && -O $file && ! -L $file ]]; then rm -f "$file"; fi
done < <(sed -nE 's/.*window (created|flushed) pid=([0-9]+) wid=([0-9]+).*/\2 \3/p' "$logdir/wayland.log" | sort -u)
rm -f "$sock" "$pidfile"
slog "cleanup: removed $sock"
slog "session end status=$rc"
exit "$rc"
