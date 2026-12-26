#!/usr/bin/env bash
# Sourced by the VM runners: the Mac's thermal state as `just vm-test` streams it (vm-test.sh sends one level per 3 s on
# file descriptor 3 and sets SUGARPLUM_HARNESS_THERMAL_STREAM=1; host-thermal.sh --level prints 0 nominal, 1 fair,
# 2 serious, 3 critical).
#   thermal_drain          consume the queued samples; the last one is $thermal_state (nominal|fair|serious|critical|unknown)
#   thermal_note LABEL     thermal_drain, then print `THERMAL LABEL elapsed_s=N host_thermal=STATE` (the line the
#                          runners' harness.log records, like the STARTUP lines of sugarplum-vm-readiness.sh)
# Without the stream (a run started by hand over ssh) the state stays `unknown`: that is a fact about the run, not nominal.
thermal_state=unknown

thermal_drain() {
    local sample
    if [[ ${SUGARPLUM_HARNESS_THERMAL_STREAM:-0} == 1 ]]; then
        while IFS= read -r -t 0.01 -u 3 sample; do
            case $sample in
                0) thermal_state=nominal ;;
                1) thermal_state=fair ;;
                2) thermal_state=serious ;;
                3) thermal_state=critical ;;
                *) thermal_state=unknown ;;
            esac
        done 2>/dev/null
    fi
}

thermal_note() {
    thermal_drain
    printf 'THERMAL %s elapsed_s=%s host_thermal=%s\n' "$1" "$SECONDS" "$thermal_state"
}
