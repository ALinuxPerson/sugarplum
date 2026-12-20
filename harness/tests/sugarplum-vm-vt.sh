#!/usr/bin/env bash
# Sourced by the DRM runners. VT safety for every run that takes the display from KDE.
# KDE's VT (the "home VT") is not assumed: with SDDM autologin KDE runs on tty2, without it on tty1. It is the VT of
# the logind session on seat0 that is the live KDE Plasma session (aqua_vt_home).
#   aqua_vt_home                          prints "SESSION VT" of that session. Chosen among seat0 sessions of class user
#                                         whose type is a graphical one, whose desktop is KDE/Plasma (or empty, never
#                                         sugarplum), with a VT number and a State other than closing; an Active one wins,
#                                         then the newest. Fails with a message in the log if there is none.
#   aqua_vt_enter VT COMPOSITOR_PIDFILE   resolves the home VT once, checks seatd is active and the home VT is the active
#                                         one, refuses VT if it is the home VT, belongs to any live logind session (the
#                                         greeter's, a Sugarplum session's) or has a process on it; starts a detached
#                                         watchdog given the home VT; switches to VT and verifies it.
#   aqua_vt_restore                       idempotent: TERM the compositor named in the pidfile (KILL after 3 s),
#                                         switch back to the home VT (KILL the compositor and retry once if it is not
#                                         active), log the KDE session's Active state, stop the watchdog. Prints
#                                         VT_RESTORE_FAILED if the home VT is still not active.
#   aqua_vt_kde_active                    prints "session=ID Active=yes|no" for the home session ("session=none
#                                         Active=unknown" if there is none).
# Log lines other scripts read: "vt: ttyN active session=ID Active=yes" after a restore (N is the home VT) and
# "vt: restoring ttyN". After aqua_vt_enter, $aqua_vt_home_id and $aqua_vt_home_vt hold the home session and VT.
# The watchdog (setsid, survives SSH loss) does the same restore when the runner PID disappears or
# SUGARPLUM_HARNESS_VT_DEADLINE seconds (default 600) pass. Runners install:
#   trap aqua_vt_restore EXIT; trap 'exit 130' INT; trap 'exit 143' TERM; trap 'exit 129' HUP
# Needs SUDO_ASKPASS (the runners set it to $stage/vm-askpass.sh) and bash 4.
# shellcheck disable=SC2154  # $stage comes from the sourcing runner

aqua_vt_num=
aqua_vt_pidfile=
aqua_vt_watchdog_file=
aqua_vt_home_id=
aqua_vt_home_vt=

# True when the process exists and is not a zombie (kill -0 succeeds on unreaped children).
aqua_vt_alive() {
    kill -0 "$1" 2>/dev/null && ! grep -q '^State:[[:space:]]*Z' "/proc/$1/status" 2>/dev/null
}

aqua_vt_log() { printf '%s vt: %s\n' "$(date +%H:%M:%S.%3N)" "$*"; }

aqua_vt_active() { cat /sys/class/tty/tty0/active 2>/dev/null; }

aqua_vt_home() {
    local id props key value best='' best_vt='' best_active=no listing
    local seat class type desktop vtnr state active rank best_rank
    listing=$(loginctl list-sessions --no-legend 2>/dev/null) || listing=
    while read -r id _; do
        [[ -n $id ]] || continue
        props=$(loginctl show-session "$id" -p Seat -p Class -p Type -p Desktop -p VTNr -p State -p Active 2>/dev/null) || continue
        seat='' class='' type='' desktop='' vtnr='' state='' active=''
        while IFS='=' read -r key value; do
            case $key in
                Seat) seat=$value ;;
                Class) class=$value ;;
                Type) type=$value ;;
                Desktop) desktop=${value,,} ;;
                VTNr) vtnr=$value ;;
                State) state=$value ;;
                Active) active=$value ;;
            esac
        done <<< "$props"
        [[ $seat == seat0 && $class == user && $type =~ ^(wayland|x11|mir)$ ]] || continue
        [[ $vtnr =~ ^[1-9][0-9]*$ && -n $state && $state != closing ]] || continue
        case $desktop in '' | *kde* | *plasma*) ;; *) continue ;; esac
        rank=0 best_rank=0
        [[ $active == yes ]] && rank=1
        [[ $best_active == yes ]] && best_rank=1
        # An active session wins, then the newest.
        if [[ -z $best ]] || ((rank > best_rank)) \
            || { ((rank == best_rank)) && [[ $id =~ ^[0-9]+$ && $best =~ ^[0-9]+$ ]] && ((id > best)); }; then
            best=$id best_vt=$vtnr best_active=$active
        fi
    done <<< "$listing"
    if [[ -z $best ]]; then
        aqua_vt_log "no live KDE session on seat0 ($(tr '\n' ';' <<< "$listing" | tr -s ' '))" >&2
        return 1
    fi
    printf '%s %s\n' "$best" "$best_vt"
}

# True when a live logind session (not closing) has VT $1; prints its id and class.
aqua_vt_session_on() {
    local id props vtnr state class
    while read -r id _; do
        [[ -n $id ]] || continue
        props=$(loginctl show-session "$id" -p VTNr -p State -p Class 2>/dev/null) || continue
        vtnr=$(sed -n 's/^VTNr=//p' <<< "$props")
        state=$(sed -n 's/^State=//p' <<< "$props")
        class=$(sed -n 's/^Class=//p' <<< "$props")
        if [[ $vtnr == "$1" && $state != closing ]]; then
            printf '%s (%s)' "$id" "$class"
            return 0
        fi
    done < <(loginctl list-sessions --no-legend 2>/dev/null)
    return 1
}

aqua_vt_kde_active() {
    local id=$aqua_vt_home_id home
    if [[ -z $id ]]; then
        home=$(aqua_vt_home 2>/dev/null) || home=
        id=${home%% *}
    fi
    if [[ -n $id ]]; then
        printf 'session=%s Active=%s' "$id" "$(loginctl show-session "$id" -p Active --value 2>/dev/null)"
    else
        printf 'session=none Active=unknown'
    fi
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
    local vt=$1 pidfile=$2 home on
    [[ $vt =~ ^[1-9][0-9]*$ ]] || { aqua_vt_log "bad VT $vt"; return 1; }
    home=$(aqua_vt_home) || return 1
    aqua_vt_home_id=${home% *}
    aqua_vt_home_vt=${home#* }
    if [[ $vt == "$aqua_vt_home_vt" ]]; then
        aqua_vt_log "refusing VT $vt: it is KDE's (session $aqua_vt_home_id)"
        return 1
    fi
    if on=$(aqua_vt_session_on "$vt"); then
        aqua_vt_log "refusing VT $vt: logind session $on is on it"
        return 1
    fi
    systemctl is-active --quiet seatd || { aqua_vt_log "seatd is not active"; return 1; }
    [[ $(aqua_vt_active) == "tty$aqua_vt_home_vt" ]] || { aqua_vt_log "tty$aqua_vt_home_vt (KDE) is not active (got $(aqua_vt_active))"; return 1; }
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
        runner=$1 pidfile=$2 deadline=$3 end=$((SECONDS + $3)) home=$6
        export SUDO_ASKPASS=$4
        while kill -0 "$runner" 2>/dev/null && ((SECONDS < end)); do sleep 1; done
        pid=$(cat "$pidfile" 2>/dev/null || true)
        if [[ -n $pid ]] && kill -0 "$pid" 2>/dev/null; then
            kill -TERM "$pid" 2>/dev/null || true
            sleep 3
            kill -KILL "$pid" 2>/dev/null || true
        fi
        [[ $(cat /sys/class/tty/tty0/active) == "tty$home" ]] || timeout 5 sudo -A chvt "$home"
    ' watchdog "$$" "$pidfile" "${SUGARPLUM_HARNESS_VT_DEADLINE:-600}" "${SUDO_ASKPASS:-$stage/vm-askpass.sh}" "$aqua_vt_watchdog_file" "$aqua_vt_home_vt" \
        </dev/null >/dev/null 2>&1 &
    aqua_vt_log "watchdog started deadline=${SUGARPLUM_HARNESS_VT_DEADLINE:-600}s home=tty$aqua_vt_home_vt"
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
    local rc=0 home=tty$aqua_vt_home_vt
    aqua_vt_log "restoring $home"
    aqua_vt_stop_compositor
    timeout 5 sudo -A chvt "$aqua_vt_home_vt" || true
    sleep 0.5
    if [[ $(aqua_vt_active) != "$home" ]]; then
        local pid
        pid=$(cat "$aqua_vt_pidfile" 2>/dev/null || true)
        [[ -z $pid ]] || kill -KILL "$pid" 2>/dev/null || true
        sleep 1
        timeout 5 sudo -A chvt "$aqua_vt_home_vt" || true
        sleep 0.5
    fi
    if [[ $(aqua_vt_active) == "$home" ]]; then
        aqua_vt_log "$home active $(aqua_vt_kde_active)"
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
