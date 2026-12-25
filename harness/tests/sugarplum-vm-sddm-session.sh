#!/usr/bin/env bash
# VM side: install and check the sugarplum SDDM session. Run from ~/sugarplum-work/stage.
#   sugarplum-vm-sddm-session.sh install    install the launcher, desktop file and /etc/sddm.conf.d/sugarplum.conf
#                                      (ReuseSession=false; sudo), print sha256 (idempotent). Needs a one-time SDDM restart
#   sugarplum-vm-sddm-session.sh uninstall  remove all three
#   sugarplum-vm-sddm-session.sh desktop|systemuiserver|controlcenter
#                                      one login with Finder and Dock; systemuiserver adds Apple's SystemUIServer and
#                                      menu extras. controlcenter tests both extras with ControlCenter
#                                      and defaults to a 480 s deadline.
#   sugarplum-vm-sddm-session.sh check      greeter round trip: SwitchToGreeter, log in as alp through uinput, Calculator
#                                      2+3=, Ctrl+Alt+Backspace logout, back to KDE's VT (tty1, or tty2 with autologin). Needs install first.
# In every mode Dock, Finder, Calculator, TextEdit, SystemUIServer and ControlCenter are on Apple's own SkyLight. Once there was
# a session, the run ends with session/apple-skylight-report.txt and the APPLE_SKYLIGHT_* lines (sugarplum-vm-apple-skylight.sh)
# on those of the six it started. It fails if one loaded another SkyLight, or if Calculator does not have the keyboard layout of
# the session. A degraded result alone does not change the exit status.
# check evidence goes to ~/sugarplum-work/logs/sddm-session-<stamp>.XXXXXX/ (harness.log, PNGs, loginctl dumps,
# a copy of the session logs). Steps a..h print PASS/FAIL/SKIP at the end; exit status is non-zero on any FAIL.
# The EXIT trap (and a detached watchdog that survives SSH loss) stops the session windowserver, restores
# /var/lib/sddm/state.conf, removes session/keyboard-layout and returns to KDE's VT. Bounded by SUGARPLUM_HARNESS_SDDM_DEADLINE seconds (default 300).
# shellcheck disable=SC2034  # aqua_input_dir is read by aqua_input
set -Eeuo pipefail
umask 077
work=$HOME/sugarplum-work
stage=$work/stage
export SUDO_ASKPASS=$stage/vm-askpass.sh
launcher_dst=/usr/local/bin/sugarplum-session
desktop_dir=/usr/local/share/wayland-sessions
desktop_dst=$desktop_dir/sugarplum.desktop
launcher_src=$stage/sugarplum-session.sh
desktop_src=$stage/sddm/sugarplum.desktop
conf_dir=/etc/sddm.conf.d
conf_dst=$conf_dir/sugarplum.conf
conf_src=$stage/sddm/sugarplum-sddm.conf
legacy_conf=$conf_dir/aqua4darling.conf
state_conf=/var/lib/sddm/state.conf
stock=/usr/local/libexec/darling/usr/lib/dyld
session=$work/session
sock=$session/windowserver.sock
deadline=${SUGARPLUM_HARNESS_SDDM_DEADLINE:-300}

# True when the running sddm daemon started before the conf file was written (it has not read ReuseSession=false).
sddm_stale() {
    local pid started
    pid=$(pgrep -xo sddm) || return 1
    started=$(date -d "$(ps -o lstart= -p "$pid")" +%s) || return 1
    (( started < $(stat -c %Y "$conf_dst") ))
}
# install_file MODE SRC DST: install only when the content differs, so an unchanged conf keeps its mtime and does
# not look newer than the running SDDM daemon.
install_file() {
    if sudo -A cmp -s "$2" "$3"; then echo "unchanged $3"; return 0; fi
    sudo -A install -o root -g root -m "$1" "$2" "$3"
}

case ${1:-} in
    install)
        [[ ! -e $session/windowserver.pid ]] || { echo "Session pid file present" >&2; exit 1; }
        bash "$stage/sugarplum-vm-apple-lsd.sh" desktop
        sudo -A install -d -o root -g root -m 0755 "$desktop_dir"
        install_file 0755 "$launcher_src" "$launcher_dst"
        install_file 0644 "$desktop_src" "$desktop_dst"
        sudo -A install -d -o root -g root -m 0755 "$conf_dir"
        install_file 0644 "$conf_src" "$conf_dst"
        # An equivalent configuration already loaded by SDDM does not require a restart.
        if [[ -f $legacy_conf ]] && cmp -s <(sed '/^#/d' "$legacy_conf") <(sed '/^#/d' "$conf_src"); then
            sudo -A touch -r "$legacy_conf" "$conf_dst"
        fi
        sudo -A rm -f "$desktop_dir/aqua4darling.desktop" /usr/local/bin/aqua4darling-session "$legacy_conf"
        sha256sum "$launcher_dst" "$desktop_dst" "$conf_dst"
        if sddm_stale; then echo 'NOTE: SDDM must be restarted to read ReuseSession=false (this ends graphical sessions)'; fi
        exit 0 ;;
    uninstall)
        sudo -A rm -f "$launcher_dst" "$desktop_dst" "$conf_dst"
        echo "removed $launcher_dst $desktop_dst $conf_dst"
        exit 0 ;;
    systemuiserver|controlcenter)
        mode=$1
        menu_extra=${SUGARPLUM_HARNESS_MENU_EXTRA:-both}
        if [[ $mode == controlcenter ]]; then menu_extra=both; fi
        case $menu_extra in
            both) menu_bundles=("Menu Extras/Eject.menu" "Menu Extras/TimeMachine.menu") ;;
            eject) menu_bundles=("Menu Extras/Eject.menu") ;;
            timemachine) menu_bundles=("Menu Extras/TimeMachine.menu") ;;
            *) echo "Unsupported SUGARPLUM_HARNESS_MENU_EXTRA: $menu_extra" >&2; exit 2 ;;
        esac
        core=$work/prefix-apple-desktop/System/Library/CoreServices
        [[ ! -e $session/windowserver.pid && $(realpath "$core") == "$core" && ! -L "$core/Menu Extras" ]]
        mkdir -p "$core/Menu Extras"
        if [[ $mode == controlcenter ]]; then
            menu_bundles+=(ControlCenter.app)
            deadline=${SUGARPLUM_HARNESS_SDDM_DEADLINE:-480}
        fi
        for bundle in SystemUIServer.app "${menu_bundles[@]}"; do
            src=$stage/${bundle##*/}
            dest=$core/$bundle
            [[ ! -L $dest ]]
            if [[ ! -e $dest ]]; then cp -a "$src" "$dest"; fi
            diff -qr --no-dereference "$src" "$dest"
            binary=$dest/Contents/MacOS/${src##*/}
            chmod 755 "${binary%.*}"
        done ;;
    check|desktop) mode=$1 ;;
    *) echo "Usage: $0 {install|uninstall|check|desktop|systemuiserver|controlcenter}" >&2; exit 2 ;;
esac

# The session launcher has no harness environment: pass SUGARPLUM_HARNESS_OS_LOG_DEBUG on as a file it looks for.
mkdir -p "$session"
if [[ ${SUGARPLUM_HARNESS_OS_LOG_DEBUG:-0} == 1 ]]; then : > "$session/os-log-debug"; else rm -f "$session/os-log-debug"; fi
logs=$(mktemp -d "$work/logs/sddm-session-$(date +%Y%m%d-%H%M%S).XXXXXX")
echo "LOGS=$logs"
exec > >(tee "$logs/harness.log") 2>&1
# shellcheck source=harness/sugarplum-vm-vt.sh
source "$stage/sugarplum-vm-vt.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"
# shellcheck source=harness/tests/sugarplum-vm-binaries.sh
source "$stage/sugarplum-vm-binaries.sh"
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$stage/sugarplum-vm-apple-skylight.sh"
aqua_input_dir=$logs
start=$SECONDS
python=/usr/bin/python3

log() { printf '%s sddm: %s\n' "$(date +%H:%M:%S.%3N)" "$*"; }
remaining() { echo $((deadline - (SECONDS - start))); }
# wait_for DESC SECS CMD...: poll CMD every 0.5 s until it succeeds, SECS or the global deadline passes.
wait_for() {
    local desc=$1 secs=$2 end left
    shift 2
    left=$(remaining)
    ((secs <= left)) || secs=$left
    end=$((SECONDS + secs))
    while ((SECONDS < end)); do
        if "$@"; then return 0; fi
        sleep 0.5
    done
    if "$@"; then return 0; fi
    log "timeout waiting for $desc (${secs}s)"
    return 1
}
sha() { sha256sum "$1" | cut -d' ' -f1; }
alive() { aqua_vt_alive "$1"; }

# --- state ---
kde_id=
kde_vt=
new_id=
ws_logdir=
state_modified=0
menu_extra=${menu_extra:-}
before_dyld=$(stat -c '%y' "$stock")
declare -a results=()
declare -A greeters_before=() sessions_before=()
watchdog_file=$logs/watchdog.pid

ws_pid() { cat "$session/windowserver.pid" 2>/dev/null || true; }
ws_alive() { local p; p=$(ws_pid); [[ -n $p ]] && alive "$p"; }
launcher_alive() { pgrep -f 'bin/sugarplum-session' >/dev/null 2>&1; }
active_tty() { cat /sys/class/tty/tty0/active; }
greeter_pids() { pgrep -f 'sddm-greeter' 2>/dev/null || true; }
session_exists() { loginctl show-session "$1" -p Id >/dev/null 2>&1; }
# Find KDE's session and VT (aqua_vt_home in sugarplum-vm-vt.sh) and keep them in kde_id and kde_vt.
resolve_kde() {
    local home
    home=$(aqua_vt_home) || return 1
    kde_id=${home% *}
    kde_vt=${home#* }
}
kde_active() { [[ $(loginctl show-session "$kde_id" -p Active --value 2>/dev/null) == yes ]]; }
dump_sessions() { loginctl list-sessions --no-legend 2>/dev/null || true; }

# Print "display auth vt" for each Xorg process: ":1 /run/sddm/xauth_x 3".
# xorg_list: one "DISPLAY AUTH VT" line per Xorg. SDDM starts Xorg with -displayfd and no :N argument, so the display
# comes from the X11 socket the process listens on (ss needs root to name root's processes).
xorg_list() {
    local pid args word prev display auth vt listeners
    listeners=$(sudo -A ss -xlpn 2>/dev/null || true)
    while read -r pid args; do
        display='' auth='' vt='' prev=''
        for word in $args; do
            case $word in
                :[0-9]*) display=$word ;;
                vt[0-9]*) vt=${word#vt} ;;
            esac
            [[ $prev == -auth ]] && auth=$word
            prev=$word
        done
        if [[ -z $display ]]; then
            display=$(awk -v p="pid=$pid," '$0 ~ p && match($0, /\/tmp\/\.X11-unix\/X[0-9]+/) {
                print ":" substr($0, RSTART + 16, RLENGTH - 16); exit }' <<< "$listeners")
        fi
        [[ -z $display ]] || echo "$display ${auth:--} ${vt:--}"
    done < <(pgrep -a Xorg || true)
    return 0
}
x_sockets() { ls /tmp/.X11-unix 2>/dev/null || true; }

# capture_x NAME: PNG of the X display on the active VT (fallback: newest Xorg) into $logs/NAME.png.
capture_x() {
    local name=$1 tty vt display auth line best='' out=$logs/$1.png
    tty=$(active_tty)
    vt=${tty#tty}
    while read -r display auth line; do
        [[ $auth != - ]] || continue
        best="$display $auth"
        if [[ $line == "$vt" ]]; then break; fi
    done < <(xorg_list)
    if [[ -z $best ]]; then log "capture $name: no Xorg with -auth found"; return 1; fi
    read -r display auth <<< "$best"
    log "capture $name from display $display auth $auth (active $tty)"
    if timeout -k 2 15 sudo -A env XAUTHORITY="$auth" import -window root -display "$display" "$out" 2>> "$logs/capture.err" && [[ -s $out ]]; then
        sudo -A chown "$(id -u):$(id -g)" "$out"
        return 0
    fi
    if timeout -k 2 15 sudo -A env XAUTHORITY="$auth" xwd -root -display "$display" -out "$logs/$name.xwd" 2>> "$logs/capture.err" \
        && sudo -A chown "$(id -u):$(id -g)" "$logs/$name.xwd" \
        && convert "$logs/$name.xwd" "$out" 2>> "$logs/capture.err" && [[ -s $out ]]; then
        return 0
    fi
    log "capture $name failed (see capture.err)"
    return 1
}

ctrl_alt_backspace() { aqua_input 10 keys 29 56 14 -14 -56 -29; }

restore_state_conf() {
    ((state_modified)) || return 0
    local mode owner
    mode=$(cat "$logs/state.conf.mode")
    owner=$(cat "$logs/state.conf.owner")
    sudo -A install -o "${owner%:*}" -g "${owner#*:}" -m "$mode" "$logs/state.conf.saved" "$state_conf" && state_modified=0
    log "restored $state_conf"
}

ensure_kde() {
    [[ -n $kde_id ]] || resolve_kde || true
    if [[ -z $kde_id ]] || [[ $(active_tty) != "tty$kde_vt" ]] || ! kde_active; then
        [[ -z $kde_vt ]] || timeout 5 sudo -A chvt "$kde_vt" || true
        [[ -z $kde_id ]] || timeout 5 sudo -A loginctl activate "$kde_id" || true
    fi
    local _
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        [[ -n $kde_id ]] && [[ $(active_tty) == "tty$kde_vt" ]] && kde_active && return 0
        sleep 0.5
    done
    return 1
}

# On this VM SDDM starts a separate PAM wallet helper for every login. With
# no Plasma startup handshake it can keep a logged-out test scope alive forever.
finish_wallet_helper() {
    local id=$1 pid scope
    [[ $id =~ ^[0-9]+$ && $id != "$kde_id" ]] || return 1
    [[ $(loginctl show-session "$id" -p Desktop --value) == sugarplum ]] || return 1
    [[ $(loginctl show-session "$id" -p State --value) == closing ]] || return 1
    scope=/sys/fs/cgroup/user.slice/user-$(id -u).slice/session-$id.scope
    pid=$(cat "$scope/cgroup.procs") || return 1
    [[ $pid =~ ^[0-9]+$ && $(readlink "/proc/$pid/exe") == /usr/bin/kwalletd6 ]] || return 1
    grep -zxq -- '--pam-login' "/proc/$pid/cmdline" || return 1
    log "stopping idle PAM wallet helper in closed test session $id"
    loginctl kill-session --signal=KILL "$id"
}

# The report and the verdict on the apps on Apple's SkyLight that the session started, from the copy of its logs in
# $logs/session. finish() runs it in a subshell, so that no mistake in here can stop that: it only fails the run. An app is
# judged by the window list of when it was ready, since a run closes some of the windows, and Calculator by its first start.
session_verdict() {
    local logs=$logs/session DPREFIX=$work/prefix-apple-desktop
    local app dir layout due i status=0 windows_up=1 browser_due=0 apps=() app_logs=()
    local apple_skylight_expected_letters='' apple_skylight_expected_unhandled=(HWCaptureWindowListToIOSurface)
    case $mode in
        desktop) due=(calculator@calculator finder@finder textedit@textedit-ready dock@desktop) browser_due=1 ;;
        check) due=(calculator@calculator finder@desktop dock@desktop) ;;
        controlcenter) due=(finder@desktop dock@desktop systemuiserver@systemuiserver controlcenter@controlcenter) ;;
        *) due=(finder@desktop dock@desktop systemuiserver@systemuiserver) ;;
    esac
    for app in "${due[@]}"; do
        dir=${app%@*}
        case $dir in # as start_desktop_client names them
            finder) dir=Finder ;;
            dock) dir=Dock ;;
            systemuiserver) dir=SystemUIServer ;;
            controlcenter) dir=ControlCenter ;;
        esac
        [[ -f $logs/$dir/app.log ]] || continue
        apps+=("$app")
        app_logs+=("$logs/$dir/app.log")
        # Saved once the window that the run waits for was up.
        [[ -f $logs/aw-${app#*@}.json ]] || windows_up=0
    done
    apple_skylight_report
    ((${#apps[@]})) || return 0
    for i in "${!apps[@]}"; do
        apple_skylight_image_line "${apps[i]%@*}" "${app_logs[i]}" || status=1
    done
    # The layout lines are about the first app, and only Calculator's layout is checked.
    if [[ ${apps[0]} == calculator@* ]]; then
        layout=$(sed -n 's/^.* keyboard layout=//p' "$logs/session.log")
        apple_skylight_expected_letters=$(apple_skylight_layout_letters "$layout")
        apple_skylight_layout_line "$logs/windowserver.log" > /dev/null || status=1
    fi
    apple_skylight_verdict "$logs/windowserver.log"
    return "$status"
}

finish() {
    local rc=$? p _ r
    trap - EXIT
    log "cleanup (rc=$rc)"
    if ws_alive || launcher_alive; then
        p=$(ws_pid)
        log "session windowserver still running pid=${p:-?}: SIGTERM"
        [[ -z $p ]] || kill -TERM "$p" 2>/dev/null || true
        for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do ws_alive || break; sleep 0.5; done
        if ws_alive; then kill -KILL "$p" 2>/dev/null || true; log "SIGKILL windowserver"; fi
    fi
    if [[ -n $new_id ]] && session_exists "$new_id"; then
        for _ in 1 2 3 4 5 6 7 8 9 10; do
            session_exists "$new_id" || break
            finish_wallet_helper "$new_id" || true
            sleep 0.5
        done
        session_exists "$new_id" && { log "terminating session $new_id"; sudo -A loginctl terminate-session "$new_id" || true; }
    fi
    restore_state_conf || rc=1
    ensure_kde || { echo "VT_RESTORE_FAILED active=$(active_tty)"; rc=1; }
    # An ordinary login must not get the layout of this run.
    rm -f "$session/keyboard-layout" || log "could not remove $session/keyboard-layout"
    log "greeter pids now: $(greeter_pids | tr '\n' ' ')"
    dump_sessions > "$logs/sessions-final.txt"
    if [[ -n $ws_logdir && -d $ws_logdir ]]; then
        mkdir -p "$logs/session"
        cp "$work/prefix-apple-desktop/var/log/apple-runningboardd.stderr" "$logs/runningboardd.log" 2>/dev/null || true
        cp "$work/prefix-apple-desktop/var/log/apple-launchservicesd.stderr" "$logs/launchservicesd.log" 2>/dev/null || true
        cp -a "$ws_logdir/." "$logs/session/" 2>/dev/null || true
    fi
    if [[ -f $watchdog_file ]]; then
        p=$(cat "$watchdog_file" 2>/dev/null || true)
        [[ -z $p ]] || kill -- "-$p" 2>/dev/null || true
    fi
    local after
    after=$(stat -c '%y' "$stock")
    printf 'Stock dyld mtime before=%s after=%s\n' "$before_dyld" "$after"
    [[ $before_dyld == "$after" ]] || { echo 'FAIL stock dyld mtime changed'; rc=1; }
    if [[ -d $logs/session ]]; then
        (session_verdict) || { echo "FAIL the verdict on the apps on Apple's SkyLight"; [[ $rc != 0 ]] || rc=1; }
    fi
    local id line
    for id in a b c d e f g h; do
        line=SKIP
        for r in "${results[@]}"; do [[ $r == "PASS $id "* || $r == "FAIL $id "* ]] && line=$r; done
        if [[ $line == SKIP ]]; then echo "SKIP $id"; else echo "$line"; fi
        [[ $line != FAIL* ]] || rc=1
    done
    if ((rc)); then echo "SDDM_SESSION_CHECK FAIL (rc=$rc)"; else echo 'SDDM_SESSION_CHECK PASS'; fi
    exit "$rc"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

# --- step runner ---
failed=0
run_step() {
    local id=$1 title=$2 fn=$3
    if ((failed)); then return 0; fi
    log "=== step $id: $title ==="
    if "$fn"; then
        results+=("PASS $id $title")
    else
        results+=("FAIL $id $title")
        failed=1
    fi
}

sudo -A -v

# Detached watchdog: even if this runner dies, restore state.conf, stop the session and return to KDE's VT (resolved now,
# so a session that appears later cannot confuse the restore).
resolve_kde || log 'no live KDE session; the watchdog will not switch VTs'
# shellcheck disable=SC2016  # the watchdog body expands its own variables
setsid bash -c '
    echo "$BASHPID" > "$1"
    runner=$2 end=$((SECONDS + $3 + 30)) saved=$4 conf=$5 session=$6 home=$8
    export SUDO_ASKPASS=$7
    while kill -0 "$runner" 2>/dev/null && ((SECONDS < end)); do sleep 1; done
    pid=$(cat "$session/windowserver.pid" 2>/dev/null || true)
    if [[ -n $pid ]] && kill -0 "$pid" 2>/dev/null; then
        kill -TERM "$pid" 2>/dev/null || true
        sleep 4
        kill -KILL "$pid" 2>/dev/null || true
    fi
    if [[ -f $saved ]]; then
        sudo -A install -o "$(cut -d: -f1 "$saved.owner")" -g "$(cut -d: -f2 "$saved.owner")" -m "$(cat "$saved.mode")" "$saved" "$conf"
    fi
    rm -f "$session/keyboard-layout"
    [[ -z $home || $(cat /sys/class/tty/tty0/active) == "tty$home" ]] || timeout 5 sudo -A chvt "$home"
' watchdog "$watchdog_file" "$$" "$deadline" "$logs/state.conf.saved" "$state_conf" "$session" "$SUDO_ASKPASS" "$kde_vt" \
    </dev/null >/dev/null 2>&1 &
log "watchdog started deadline=${deadline}s+30"

# The launcher gets the keyboard layout as a file too. finish() and the watchdog remove it, so it is only written now that both
# are there.
if [[ -n ${SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT:-} ]]; then
    printf '%s\n' "$SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT" > "$session/keyboard-layout"
else
    rm -f "$session/keyboard-layout"
fi

step_a() {
    local ok=0
    if [[ $(sha "$launcher_dst" 2>/dev/null) != "$(sha "$launcher_src")" ]]; then log "installed launcher differs from staged (run install)"; ok=1; fi
    if [[ $(sha "$desktop_dst" 2>/dev/null) != "$(sha "$desktop_src")" ]]; then log "installed desktop file differs from staged (run install)"; ok=1; fi
    if [[ $(sha "$conf_dst" 2>/dev/null) != "$(sha "$conf_src")" ]]; then log "installed $conf_dst differs from staged or is missing (run install)"; ok=1; fi
    ((ok == 0)) || return 1
    if sddm_stale; then
        log 'the running sddm daemon started before sugarplum.conf: it has not read ReuseSession=false and a login would reactivate KDE. Restart SDDM once (this ends graphical sessions).'
        return 1
    fi
    sha256sum "$launcher_dst" "$desktop_dst" "$conf_dst"
    resolve_kde || { log 'no live KDE session'; return 1; }
    [[ $(loginctl show-session "$kde_id" -p Active --value) == yes ]] || { log "KDE session $kde_id not Active"; return 1; }
    [[ $(active_tty) == "tty$kde_vt" ]] || { log "tty$kde_vt (KDE) not active ($(active_tty))"; return 1; }
    if ws_alive || launcher_alive || [[ -S $sock ]]; then log 'a session windowserver or socket already exists'; return 1; fi
    [[ -x $work/bin/sugarplum-windowserver ]] || { log 'missing windowserver binary'; return 1; }
    log "KDE session=$kde_id vt=$kde_vt stock dyld mtime=$before_dyld"
    dump_sessions | tee "$logs/sessions-before.txt"
    log "active VT: $(active_tty)"
    x_sockets > "$logs/x11-before.txt"
    log "X11 sockets: $(tr '\n' ' ' < "$logs/x11-before.txt")"
    log "sddm-greeter pids: $(greeter_pids | tr '\n' ' ')"
    local p id _
    for p in $(greeter_pids); do greeters_before[$p]=1; done
    while read -r id _; do [[ -z $id ]] || sessions_before[$id]=1; done < <(dump_sessions)
    xorg_list | tee "$logs/xorg-before.txt"
}

step_b() {
    # shellcheck disable=SC2024  # the copies belong to the runner user on purpose
    sudo -A cat "$state_conf" > "$logs/state.conf.saved" || return 1
    # shellcheck disable=SC2024
    sudo -A stat -c '%a' "$state_conf" > "$logs/state.conf.mode" || return 1
    # shellcheck disable=SC2024
    sudo -A stat -c '%U:%G' "$state_conf" > "$logs/state.conf.owner" || return 1
    awk -v sess="$desktop_dst" '
        function emit() { if (!s) print "Session=" sess; if (!u) print "User=alp" }
        /^\[/ { if (inlast) emit(); inlast = ($0 == "[Last]"); if (inlast) found = 1 }
        inlast && /^Session=/ { print "Session=" sess; s = 1; next }
        inlast && /^User=/ { print "User=alp"; u = 1; next }
        { print }
        END { if (inlast) emit(); if (!found) { print ""; print "[Last]"; print "Session=" sess; print "User=alp" } }
    ' "$logs/state.conf.saved" > "$logs/state.conf.new" || return 1
    state_modified=1
    sudo -A install -o root -g root -m 0644 "$logs/state.conf.new" "$state_conf" || return 1
    sudo -A cat "$state_conf" | tee "$logs/state.conf.active"
    grep -q "^Session=$desktop_dst\$" "$logs/state.conf.active"
}

greeter_new() {
    local p
    for p in $(greeter_pids); do [[ -n ${greeters_before[$p]:-} ]] || return 0; done
    return 1
}
# greeter_on_active_vt: a greeter process (new or reused by SDDM) runs on the active VT, which is not KDE's.
greeter_on_active_vt() {
    local tty p vtnr
    tty=$(active_tty)
    [[ $tty != "tty$kde_vt" ]] || return 1
    for p in $(greeter_pids); do
        vtnr=$(sudo -A cat "/proc/$p/environ" 2>/dev/null | tr '\0' '\n' | sed -n 's/^XDG_VTNR=//p')
        [[ $vtnr == "${tty#tty}" ]] && return 0
    done
    return 1
}

step_c() {
    busctl --system call org.freedesktop.DisplayManager /org/freedesktop/DisplayManager/Seat0 \
        org.freedesktop.DisplayManager.Seat SwitchToGreeter || return 1
    wait_for 'greeter on the active VT' 30 greeter_on_active_vt || return 1
    if greeter_new; then log 'SDDM started a new greeter'; else log 'SDDM reused an existing greeter'; fi
    sleep 2
    log "greeter VT: $(active_tty) greeter pids: $(greeter_pids | tr '\n' ' ')"
    xorg_list | tee "$logs/xorg-greeter.txt"
    x_sockets > "$logs/x11-greeter.txt"
    capture_x greeter
}

step_d() {
    sleep 4
    aqua_input 15 keys 2 -2 3 -3 4 -4 5 -5 6 -6 7 -7 || return 1
    sleep 0.5
    aqua_input 10 keys 28 -28 || return 1
}

new_session_found() {
    local id name type service desktop
    while read -r id _; do
        [[ -n $id && -z ${sessions_before[$id]:-} ]] || continue
        name=$(loginctl show-session "$id" -p Name --value 2>/dev/null) || continue
        type=$(loginctl show-session "$id" -p Type --value)
        service=$(loginctl show-session "$id" -p Service --value)
        desktop=$(loginctl show-session "$id" -p Desktop --value)
        if [[ $name == alp && $service == sddm && $type == wayland && ( $desktop == sugarplum || -n $(pgrep -u alp -f 'bin/sugarplum-session' || true) ) ]]; then
            new_id=$id
            return 0
        fi
    done < <(dump_sessions)
    return 1
}
compositor_up() { ws_alive && [[ -S $sock && -f $session/current/wayland.log ]] && grep -q 'Smithay DRM compositor started' "$session/current/wayland.log"; }

step_e() {
    wait_for 'new sugarplum logind session' 45 new_session_found || return 1
    log "session id=$new_id"
    loginctl show-session "$new_id" -p Id -p Name -p Service -p Type -p Class -p Desktop -p VTNr -p State -p Active -p Remote -p Leader | tee "$logs/session-show.txt"
    wait_for 'Smithay DRM compositor started' 45 compositor_up || return 1
    ws_logdir=$(readlink -f "$session/current")
    log "session logs: $ws_logdir"
    log "windowserver pid=$(ws_pid) active VT=$(active_tty)"
    # The session installs the relay in the prefix, so what is there can only be checked once it serves.
    wait_for 'the Mach relay' 90 relay_wait "$ws_logdir/mach-relay.log" 1 || return 1
    aqua_check_binaries "$(ws_pid)" "$work/prefix-apple-desktop" || return 1
    grep -iE 'libseat|logind|seatd' "$ws_logdir/wayland.log" "$ws_logdir/windowserver.log" 2>/dev/null | head -n 5 | tee "$logs/libseat.txt" || true
    loginctl show-session "$new_id" -p State -p Active | tee -a "$logs/session-show.txt"
}

snap() { # snap NAME [flags]: PNG from the session compositor, copied into $logs
    local name=$1
    shift
    timeout -k 2 12 "$python" -I "$stage/sugarplum-vm-screenshot.py" "$sock" "$name.png" --timeout 10 "$@" || return 1
    [[ -s $ws_logdir/$name.png ]] || return 1
    cp "$ws_logdir/$name.png" "$logs/$name.png"
}

# The compositor writes the list to the session's log directory.
save_window_list() {
    local logs=$ws_logdir
    apple_skylight_window_list "$sock" "$1"
}

step_f() {
    local rc=0
    use_apps || rc=$?
    # For the report, while Darling runs.
    snapshot_processes "$ws_logdir/failed-processes.txt"
    return "$rc"
}
use_apps() {
    if [[ $mode == desktop || $mode == systemuiserver || $mode == controlcenter ]]; then
        local step_timeout=190
        if [[ $mode == controlcenter ]]; then step_timeout=380; fi
        timeout -k 3 "$step_timeout" bash "$stage/sugarplum-vm-desktop-test.sh" "$ws_logdir" "$mode" "$menu_extra"
        return $?
    fi
    local out calc_pos x y
    out=$(bash "$stage/sugarplum-vm-session-app.sh" calculator) || { printf '%s\n' "$out"; return 1; }
    printf '%s\n' "$out" | tee "$logs/session-app.txt"
    local pid wid
    pid=$(sed -n 's/.* PID=\([0-9]*\) .*/\1/p' <<< "$out" | tail -1)
    wid=$(sed -n 's/.* WID=\([0-9]*\) .*/\1/p' <<< "$out" | tail -1)
    # Calculator moves its window after the first full keypad frame, so take the latest full-keypad flush now, as
    # calculator_position in sugarplum-vm-native-events.sh does.
    sleep 1
    calc_pos=$(sed -nE "s/.*window flushed pid=$pid wid=$wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1,\\2/p" \
        "$ws_logdir/wayland.log" | tail -1)
    [[ -n $calc_pos ]] || { log 'no Calculator position'; return 1; }
    log "Calculator pid=$pid wid=$wid at $calc_pos"
    x=${calc_pos%,*} y=${calc_pos#*,}
    # The click focuses the window (same offsets as the calculator mode of sugarplum-vm-native-events.sh).
    aqua_input 18 mouse "$ws_logdir/wayland.log" "$((x + 179)),$((y + 45))" || return 1
    aqua_input 10 keys 3 -3 42 13 -13 -42 4 -4 13 -13 || return 1
    sleep 1.5
    snap calculator --cursor || return 1
    save_window_list calculator || true
    snap calculator-output --output --cursor
}

# After logout SDDM removes a display that SwitchToGreeter created and jumps back to KDE's VT when another session (KDE)
# is logged in there; otherwise it shows a greeter. Accept either and record which.
greeter_after_logout() { greeter_on_active_vt || { [[ $(active_tty) == "tty$kde_vt" ]] && kde_active; }; }
# logind keeps a logged-out session in State=closing while leftover processes run (KillUserProcesses=no).
session_closed() {
    session_exists "$new_id" || return 0
    [[ $(loginctl show-session "$new_id" -p State --value 2>/dev/null) == closing ]]
}
logout_done() { ! ws_alive && ! launcher_alive && session_closed; }

step_g() {
    ctrl_alt_backspace || return 1
    wait_for 'windowserver and launcher exit' 30 logout_done || return 1
    if session_exists "$new_id"; then
        log "session $new_id State=$(loginctl show-session "$new_id" -p State --value) (leftover processes in session-status.txt)"
        loginctl session-status "$new_id" --no-pager > "$logs/session-status.txt" 2>&1 || true
    else
        log "session $new_id removed"
    fi
    [[ ! -e $sock && ! -e $session/windowserver.pid ]] || return 1
    grep -q 'cleanup: darling shutdown status=0' "$ws_logdir/session.log" || return 1
    wait_for 'greeter or KDE after logout' 30 greeter_after_logout || return 1
    sleep 3
    log "after logout: active VT=$(active_tty) greeter pids: $(greeter_pids | tr '\n' ' ')"
    dump_sessions | tee "$logs/sessions-after-logout.txt"
    xorg_list | tee "$logs/xorg-after-logout.txt"
    if greeter_on_active_vt; then
        log 'after logout: SDDM shows a greeter'
        capture_x greeter-after-logout
    else
        log "after logout: SDDM returned to the KDE session $kde_id on tty$kde_vt"
    fi
}

step_h() {
    ensure_kde || return 1
    log "KDE session $kde_id Active=$(loginctl show-session "$kde_id" -p Active --value) tty=$(active_tty)"
}

run_step a 'preconditions' step_a
run_step b 'preselect sugarplum in state.conf' step_b
run_step c 'SwitchToGreeter and greeter capture' step_c
run_step d 'type password and Return' step_d
run_step e 'sugarplum logind session and compositor up' step_e
run_step f "$mode application checks" step_f
run_step g 'Ctrl+Alt+Backspace logout, then greeter or KDE' step_g
run_step h 'return to KDE' step_h
((failed == 0))
