#!/usr/bin/env bash
# Sourced by vm-test.sh: the variables `just vm-test` forwards to the VM, and how they reach it.
#   vm_forward_env COMMAND   prints COMMAND with `export NAME=value; ` in front for every forwarded variable that
#                            is set. An export, not a `NAME=value` prefix, so that each command of a line such as
#                            `install && check` sees them, not only the first.

vm_forward_names=(
    SUGARPLUM_HARNESS_BACKEND SUGARPLUM_HARNESS_APP_LOG SUGARPLUM_HARNESS_PIXEL_REPORT SUGARPLUM_HARNESS_VT
    SUGARPLUM_HARNESS_DOCK_TIMEOUT SUGARPLUM_HARNESS_DOCK_SWEEP SUGARPLUM_HARNESS_DOCK_MINIMIZE SUGARPLUM_HARNESS_MENU_EXTRA
    SUGARPLUM_HARNESS_MENU_PERF_ROUNDS SUGARPLUM_HARNESS_MENU_PERF_RAPID_REPEATS SUGARPLUM_HARNESS_MENU_PERF_RAPID_GAP
    SUGARPLUM_HARNESS_MENU_PERF_SWEEP_SECONDS SUGARPLUM_HARNESS_MENU_OPEN_BUDGET_MS SUGARPLUM_HARNESS_MENU_SWITCH_BUDGET_MS
    SUGARPLUM_HARNESS_MENU_GAP_BUDGET_MS SUGARPLUM_HARNESS_OS_LOG_DEBUG SUGARPLUM_WINDOWSERVER_SCALE
    SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT
    SUGARPLUM_HARNESS_SKYLIGHT_TRACE SUGARPLUM_HARNESS_TRACE_BACKTRACE SUGARPLUM_HARNESS_TRACE_FILTER
    SUGARPLUM_HARNESS_TRACE_SKIP SUGARPLUM_HARNESS_TRACE_MAX_CALLS SUGARPLUM_HARNESS_COMPOSITOR_EXIT SUGARPLUM_HARNESS_CALCULATOR_CLICKS
)

vm_forward_env() {
    local command=$1 name prefix=
    for name in "${vm_forward_names[@]}"; do
        if [[ -n ${!name:-} ]]; then prefix+="export $name=$(printf %q "${!name}"); "; fi
    done
    printf '%s%s\n' "$prefix" "$command"
}
