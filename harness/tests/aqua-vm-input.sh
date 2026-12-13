#!/usr/bin/env bash
# Sourced by the VM runners. aqua_input LIMIT SUBCOMMAND ARGS... runs aqua-vm-input.py under a hard timeout.
# Requires $stage (the stage directory). Output goes to a temp file in ${aqua_input_dir:-${logs:-/tmp}} and is
# then printed. If the helper is killed by the timeout (124 or 137) after it printed a "delivered" line, the
# input reached the guest and only teardown hung: print INPUT_HELPER_SLOW_EXIT and return 0.
# It passes --deadline LIMIT-2 so the helper reports its own overrun before timeout kills it.
# Tests override the command with the array aqua_input_cmd.
# shellcheck disable=SC2154  # $stage comes from the sourcing runner
aqua_input() {
    local limit=$1 sub=$2 out status=0 dir=${aqua_input_dir:-${logs:-/tmp}}
    shift 2
    local -a cmd
    if [[ -n ${aqua_input_cmd+x} ]]; then
        cmd=("${aqua_input_cmd[@]}")
    else
        cmd=(sudo -A /usr/bin/python3 -I "$stage/aqua-vm-input.py")
    fi
    out=$(mktemp "$dir/input-helper.XXXXXX")
    timeout -k 2 "$limit" "${cmd[@]}" "$sub" --deadline "$((limit - 2))" "$@" > "$out" 2>&1 || status=$?
    cat "$out"
    if [[ $status == 124 || $status == 137 ]] && grep -q 'delivered' "$out"; then
        printf 'INPUT_HELPER_SLOW_EXIT status=%s after delivery: %s %s\n' "$status" "$sub" "$*"
        status=0
    fi
    rm -f "$out"
    return "$status"
}
