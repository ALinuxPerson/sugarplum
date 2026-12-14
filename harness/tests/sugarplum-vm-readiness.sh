#!/usr/bin/env bash
# Sourced by the VM runner. Match a live window and budget startup from host samples.
# Only accept a flush for a window created by this launch. The shell's $!
# belongs to timeout, while the compositor sees the Darwin PID from NSLog.
ready_window() {
    local app_name=$1 attempt_dir=$2 ws=$3 first_line=$4 frame=$5 owner
    owner=$(awk -v app="$app_name" '
        { start=index($0, " " app "[") }
        start {
            $0=substr($0, start + length(app) + 2)
            if (/^[0-9]+:/) { sub(/:.*/, ""); print; exit }
        }' "$attempt_dir/app.log")
    [[ -n $owner ]] || return 1
    awk -v first="$first_line" -v owner="$owner" -v frame="$frame" '
        NR >= first && /window (created|released|flushed) pid=/ {
            line=$0
            sub(/.*window (created|released|flushed) pid=/, "", line)
            split(line, ids, " ")
            if (ids[1] != owner) next
            wid=substr(ids[2], 5)
            if (/window created /) created[wid]=1
            if (/window released /) { delete created[wid]; delete ready[wid] }
            if (created[wid] && $0 ~ frame) ready[wid]=1
        }
        END {
            for (wid in ready) { print owner, wid; exit }
            exit 1
        }' "$ws"
}
# The guest cannot measure the Mac CPU. Consume the latest queued host sample
# and only extend an in-flight deadline, even if the Mac cools during startup.
thermal_state=unknown
startup_budget() {
    local name=$1 attempt=$2 sample seconds
    if [[ ${SUGARPLUM_HARNESS_THERMAL_STREAM:-0} == 1 ]]; then
        while IFS= read -r -t 0.01 -u 3 sample; do
            case $sample in
                0) thermal_state=nominal ;;
                1) thermal_state=fair ;;
                2) thermal_state=serious ;;
                3) thermal_state=critical ;;
                *) thermal_state=unknown ;;
            esac
        done
    fi
    case $thermal_state in
        fair) seconds=45 ;;
        serious) seconds=60 ;;
        critical) seconds=90 ;;
        *) seconds=35 ;;
    esac
    if ((seconds > deadline)); then
        deadline=$seconds
        echo "STARTUP $name attempt=$attempt host_thermal=$thermal_state timeout_s=$deadline"
    fi
}
