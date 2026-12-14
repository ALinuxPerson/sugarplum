#!/usr/bin/env bash
# Sourced by the VM runners. aqua_input LIMIT SUBCOMMAND ARGS... runs sugarplum-vm-input.py under a hard timeout.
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
        cmd=(sudo -A /usr/bin/python3 -I "$stage/sugarplum-vm-input.py")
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

# Print evdev keycodes (press positive, release negative) for a US layout.
path_keys() {
    local str=$1 i c code
    local -A map=([a]=30 [b]=48 [c]=46 [d]=32 [e]=18 [f]=33 [g]=34 [h]=35 [i]=23 [j]=36
        [k]=37 [l]=38 [m]=50 [n]=49 [o]=24 [p]=25 [q]=16 [r]=19 [s]=31 [t]=20 [u]=22
        [v]=47 [w]=17 [x]=45 [y]=21 [z]=44 [1]=2 [2]=3 [3]=4 [4]=5 [5]=6 [6]=7 [7]=8
        [8]=9 [9]=10 [0]=11 ['/']=53 ['.']=52 ['-']=12 [' ']=57)
    for ((i=0; i<${#str}; i++)); do
        c=${str:i:1}
        if [[ $c == _ ]]; then
            echo "42 12 -12 -42"
        elif [[ $c == [A-Z] ]]; then
            code=${map[${c,,}]}
            echo "42 $code -$code -42"
        else
            code=${map[$c]}
            echo "$code -$code"
        fi
    done
}
