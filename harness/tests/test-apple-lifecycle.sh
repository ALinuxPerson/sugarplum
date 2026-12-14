#!/usr/bin/env bash
# Offline checks for the exact live list and foreground assertions. Bash 5.
set -euo pipefail
stage=$(cd "$(dirname "$0")" && pwd)
probe=$(mktemp -d)
logs=$probe
trap 'rm -f "$probe/calculator-boundary-selection.txt" "$probe/snapshot"; rmdir "$probe"' EXIT
touch "$probe/calculator-boundary-selection.txt"
# shellcheck source=harness/sugarplum-vm-lifecycle.sh
source "$stage/sugarplum-vm-lifecycle.sh"
dock_pid=85
dock='APP com.apple.dock 85 4097'
calc_row='APP com.apple.calculator 110 8194'
text_row='APP com.apple.TextEdit 118 12291'
file=$probe/snapshot
echo "$dock" > "$file"
verify_list "$file" - - -
printf '%s\n' "$text_row" "$dock" "$calc_row" 'FRONT 8194' > "$file"
verify_list "$file" 110 118 110
reject_list() {
    if verify_list "$file" "$@" 2>/dev/null; then
        echo "Incorrectly accepted snapshot for $*" >&2
        exit 1
    fi
}
reject_list 110 118 118
reject_list - 118 -
reject_list 111 118 110
echo "$calc_row" >> "$file"
reject_list 110 118 110
printf '%s\n' "$dock" 'APP com.apple.calculator 110 4097' 'FRONT 4097' > "$file"
reject_list 110 - 110
echo 'Apple lifecycle list tests passed.'
