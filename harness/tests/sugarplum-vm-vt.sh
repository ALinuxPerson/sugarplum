#!/usr/bin/env bash
# Sourced by the DRM runners. VT safety for every run that takes the display from KDE (tty1).
#   aqua_vt_enter VT COMPOSITOR_PIDFILE   checks seatd is active, tty1 is active, VT is free (not 1 or 2, no process
#                                         on it); starts a detached watchdog; switches to VT and verifies it.
#   aqua_vt_restore                       idempotent: TERM the compositor named in the pidfile (KILL after 3 s),
#                                         switch back to tty1 (KILL the compositor and retry once if it is not
#                                         active), log the KDE session's Active state, stop the watchdog. Prints
#                                         VT_RESTORE_FAILED if tty1 is still not active.
# The watchdog (setsid, survives SSH loss) does the same restore when the runner PID disappears or
# SUGARPLUM_HARNESS_VT_DEADLINE seconds (default 600) pass. Runners install:
#   trap aqua_vt_restore EXIT; trap 'exit 130' INT; trap 'exit 143' TERM; trap 'exit 129' HUP
# Needs SUDO_ASKPASS (the runners set it to $stage/vm-askpass.sh) and bash 5.
# shellcheck disable=SC2154  # $stage comes from the sourcing runner

aqua_vt_num=
aqua_vt_pidfile=
aqua_vt_watchdog_file=

# True when the process exists and is not a zombie (kill -0 succeeds on unreaped children).
aqua_vt_alive() {
    kill -0 "$1" 2>/dev/null && ! grep -q '^State:[[:space:]]*Z' "/proc/$1/status" 2>/dev/null
}

aqua_vt_log() { printf '%s vt: %s\n' "$(date +%H:%M:%S.%3N)" "$*"; }

aqua_vt_active() { cat /sys/class/tty/tty0/active 2>/dev/null; }

# Print the KDE session (class user, seat0, VT 1) Active value.
aqua_vt_kde_active() {
    local id
    while read -r id _; do
        [[ -n $id ]] || continue
        if [[ $(loginctl show-session "$id" -p VTNr --value 2>/dev/null) == 1 \
            && $(loginctl show-session "$id" -p Class --value 2>/dev/null) == user \
            && $(loginctl show-session "$id" -p State --value 2>/dev/null) != closing ]]; then
            printf 'session=%s Active=%s' "$id" "$(loginctl show-session "$id" -p Active --value 2>/dev/null)"
            return 0
        fi
    done < <(loginctl list-sessions --no-legend 2>/dev/null)
    printf 'session=none Active=unknown'
}

aqua_vt_stop_compositor() {
    local pid
    pid=$(cat "$aqua_vt_pidfile" 2>/dev/null || true)
    [[ -n $pid ]] && aqua_vt_alive "$pid" || return 0
    kill -TERM "$pid" 2>/dev/null || true
    local _
    for _ in 1 2 3 4 5 6; do
        aqua_vt_alive "$pid" || return 0
        sleep 0.5
    done
    kill -KILL "$pid" 2>/dev/null || true
}

aqua_vt_enter() {
    local vt=$1 pidfile=$2
    case $vt in 1 | 2) aqua_vt_log "refusing VT $vt (1 is KDE, 2 is the SDDM greeter)"; return 1 ;; esac
    [[ $vt =~ ^[0-9]+$ ]] || { aqua_vt_log "bad VT $vt"; return 1; }
    systemctl is-active --quiet seatd || { aqua_vt_log "seatd is not active"; return 1; }
    [[ $(aqua_vt_active) == tty1 ]] || { aqua_vt_log "tty1 is not active (got $(aqua_vt_active))"; return 1; }
    if [[ -n $(ps -t "tty$vt" -o pid= 2>/dev/null) ]]; then
        aqua_vt_log "tty$vt is in use"
        return 1
    fi
    aqua_vt_num=$vt
    aqua_vt_pidfile=$pidfile
    aqua_vt_watchdog_file=$(mktemp /tmp/aqua-vt-watchdog.XXXXXX)
    # shellcheck disable=SC2016  # the watchdog body expands its own variables
    setsid bash -c '
        echo "$BASHPID" > "$5"
        runner=$1 pidfile=$2 deadline=$3 end=$((SECONDS + $3))
        export SUDO_ASKPASS=$4
        while kill -0 "$runner" 2>/dev/null && ((SECONDS < end)); do sleep 1; done
        pid=$(cat "$pidfile" 2>/dev/null || true)
        if [[ -n $pid ]] && kill -0 "$pid" 2>/dev/null; then
            kill -TERM "$pid" 2>/dev/null || true
            sleep 3
            kill -KILL "$pid" 2>/dev/null || true
        fi
        [[ $(cat /sys/class/tty/tty0/active) == tty1 ]] || timeout 5 sudo -A chvt 1
    ' watchdog "$$" "$pidfile" "${SUGARPLUM_HARNESS_VT_DEADLINE:-600}" "${SUDO_ASKPASS:-$stage/vm-askpass.sh}" "$aqua_vt_watchdog_file" \
        </dev/null >/dev/null 2>&1 &
    aqua_vt_log "watchdog started deadline=${SUGARPLUM_HARNESS_VT_DEADLINE:-600}s"
    sudo -A chvt "$vt" || { aqua_vt_log "chvt $vt failed"; return 1; }
    local _
    for _ in 1 2 3 4 5 6 7 8 9 10; do
        [[ $(aqua_vt_active) == "tty$vt" ]] && { aqua_vt_log "tty$vt active"; return 0; }
        sleep 0.3
    done
    aqua_vt_log "tty$vt did not become active (got $(aqua_vt_active))"
    return 1
}

aqua_vt_restore() {
    [[ -n $aqua_vt_num ]] || return 0
    local rc=0
    aqua_vt_log "restoring tty1"
    aqua_vt_stop_compositor
    timeout 5 sudo -A chvt 1 || true
    sleep 0.5
    if [[ $(aqua_vt_active) != tty1 ]]; then
        local pid
        pid=$(cat "$aqua_vt_pidfile" 2>/dev/null || true)
        [[ -z $pid ]] || kill -KILL "$pid" 2>/dev/null || true
        sleep 1
        timeout 5 sudo -A chvt 1 || true
        sleep 0.5
    fi
    if [[ $(aqua_vt_active) == tty1 ]]; then
        aqua_vt_log "tty1 active $(aqua_vt_kde_active)"
    else
        printf 'VT_RESTORE_FAILED active=%s\n' "$(aqua_vt_active)"
        rc=1
    fi
    if [[ -f $aqua_vt_watchdog_file ]]; then
        local wd
        wd=$(cat "$aqua_vt_watchdog_file" 2>/dev/null || true)
        [[ -z $wd ]] || kill -- "-$wd" 2>/dev/null || true
        rm -f "$aqua_vt_watchdog_file"
    fi
    aqua_vt_num=
    return "$rc"
}
