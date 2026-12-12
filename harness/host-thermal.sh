#!/usr/bin/env bash
# Report the macOS host's thermal state and the settings that affect VM test timing.
# The Debian VM runs on this Mac, so read this on the host, not in the VM. No sudo.
#
#   host-thermal.sh                  full report, one key=value per line
#   host-thermal.sh --state          nominal | fair | serious | critical
#   host-thermal.sh --level          the same as a number, 0-3 (NSProcessInfo.thermalState)
#   host-thermal.sh --watch [SECS]   one timestamped line every SECS (default 3)
#   host-thermal.sh --wait [SECS]    wait up to SECS (default 900) while serious or critical,
#                                    rechecking after 5, 10, 20, 40, 80, then every 120 s
#
# nominal and fair are fine to test under; serious and critical are significant.
# Exit status: 0 on success, 1 if the state cannot be read or --wait times out,
# 2 on a usage error.
set -u

usage() {
    sed -n '2,15s/^# \{0,1\}//p' "$0"
}

level() {
    local value
    value=$(osascript -l JavaScript -e \
        'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState' 2>/dev/null) || return 1
    case $value in
        [0-3]) echo "$value" ;;
        *) return 1 ;;
    esac
}

name() {
    case $1 in
        0) echo nominal ;;
        1) echo fair ;;
        2) echo serious ;;
        3) echo critical ;;
        *) echo unknown ;;
    esac
}

# Finer-grained than thermalState on Apple silicon.
os_pressure() {
    local value
    value=$(notifyutil -g com.apple.system.thermalpressurelevel 2>/dev/null | awk '{print $2}')
    case $value in
        0) echo nominal ;;
        1) echo moderate ;;
        2) echo heavy ;;
        3) echo trapping ;;
        4) echo sleeping ;;
        *) echo unknown ;;
    esac
}

# pmset only lists limits once macOS has recorded one (mostly on Intel hosts).
pmset_limits() {
    local limits
    limits=$(pmset -g therm 2>/dev/null |
        awk -F= '/^[[:space:]]*CPU_/ { gsub(/[[:space:]]/, ""); printf "%s%s:%s", sep, $1, $2; sep="," }')
    echo "${limits:-none-recorded}"
}

report() {
    local current low_power source_name load
    current=$(level) || current=
    low_power=$(pmset -g 2>/dev/null | awk '$1 == "lowpowermode" { print $2 }')
    source_name=$(pmset -g batt 2>/dev/null | sed -n "s/^Now drawing from '\(.*\)'.*/\1/p")
    load=$(sysctl -n vm.loadavg 2>/dev/null | awk '{ print $2 "," $3 "," $4 }')
    echo "time=$(date +%Y-%m-%dT%H:%M:%S%z)"
    echo "thermal_state=$(name "$current")"
    echo "thermal_level=${current:-unknown}"
    echo "os_thermal_pressure=$(os_pressure)"
    echo "pmset_cpu_limits=$(pmset_limits)"
    echo "low_power_mode=${low_power:-unknown}"
    echo "power_source=${source_name:-unknown}"
    echo "load_1m_5m_15m=${load:-unknown}"
    echo "cpus=$(sysctl -n hw.ncpu 2>/dev/null || echo unknown)"
    [[ -n $current ]]
}

case ${1:-} in
    -h|--help) usage; exit 0 ;;
esac

if [[ $(uname -s) != Darwin ]]; then
    echo "$0: run this on the macOS host; the VM cannot see the host's thermals" >&2
    exit 1
fi

case ${2:-1} in
    *[!0-9]*|0*) usage >&2; exit 2 ;;
esac

case ${1:-} in
    '') report ;;
    --level) level ;;
    --state)
        current=$(level) || current=
        name "$current"
        [[ -n $current ]] ;;
    --watch)
        while :; do
            current=$(level) || current=
            echo "time=$(date +%H:%M:%S) thermal_state=$(name "$current")" \
                "os_thermal_pressure=$(os_pressure) pmset_cpu_limits=$(pmset_limits)" || exit 0
            sleep "${2:-3}"
        done ;;
    --wait)
        end=$((SECONDS + ${2:-900}))
        delay=5
        while :; do
            current=$(level) || current=
            if [[ $current == [01] ]]; then name "$current"; exit 0; fi
            left=$((end - SECONDS))
            if ((left <= 0)); then name "$current"; exit 1; fi
            pause=$((delay < left ? delay : left))
            echo "thermal_state=$(name "$current") rechecking_in_s=$pause" >&2
            sleep "$pause"
            delay=$((delay < 60 ? delay * 2 : 120))
        done ;;
    *) usage >&2; exit 2 ;;
esac
