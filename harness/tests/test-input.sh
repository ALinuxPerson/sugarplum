#!/usr/bin/env bash
# Offline tests for sugarplum-vm-input.py (pure logic) and sugarplum-vm-input.sh (timeout handling with stub helpers).
# Needs no /dev/uinput. Uses GNU timeout, or gtimeout from coreutils.
# shellcheck disable=SC2034  # stage, aqua_input_dir and aqua_input_cmd are read by aqua_input
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
python3 -I "$here/test-input.py"
for bad in "keys 0" "keys 127" "mouse /dev/null 1" "park 2,0"; do
    status=0
    # shellcheck disable=SC2086
    python3 -I "$here/sugarplum-vm-input.py" $bad 2>/dev/null || status=$?
    [[ $status == 2 ]] || { echo "FAIL usage exit for '$bad': $status"; exit 1; }
done
echo 'usage errors exit 2'
for script in sugarplum-vm-input.sh sugarplum-vm-apps.sh sugarplum-vm-menus.sh sugarplum-vm-pixels.sh sugarplum-vm-finder.sh sugarplum-vm-native-events.sh sugarplum-vm-paired-iokitd.sh sugarplum-vm-iosurface-wait.sh ../vm/vm-stage.sh sugarplum-vm-desktop-test.sh test-input.sh; do
    bash -n "$here/$script"
done
if command -v shellcheck >/dev/null; then
    shellcheck -x -e SC1091 "$here/sugarplum-vm-input.sh" "$here/test-input.sh"
    echo 'shellcheck clean'
else
    echo 'shellcheck not installed; skipped'
fi
if ! command -v timeout >/dev/null; then
    if command -v gtimeout >/dev/null; then
        timeout() { gtimeout "$@"; }
    else
        echo 'no timeout or gtimeout; skipping shell timeout cases'
        exit 0
    fi
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
stage=$tmp aqua_input_dir=$tmp
# shellcheck source=harness/sugarplum-vm-input.sh
source "$here/sugarplum-vm-input.sh"
stub() { printf '#!/bin/sh\n%s\n' "$2" > "$tmp/$1"; chmod +x "$tmp/$1"; aqua_input_cmd=("$tmp/$1"); }
check() { # name expected-status expected-output-regex limit
    local out status=0
    out=$(aqua_input "$4" keys 1 -1) || status=$?
    [[ $status == "$2" ]] || { echo "FAIL $1: status $status, want $2"; echo "$out"; exit 1; }
    [[ $out =~ $3 ]] || { echo "FAIL $1: output missing /$3/"; echo "$out"; exit 1; }
    echo "ok $1"
}
stub ok 'echo "input[keys] +0.1s delivered 2 key events"'
check success 0 'delivered 2' 1
stub slow 'echo "input[keys] +0.1s delivered 2 key events"; sleep 5'
check slow-after-delivery 0 'INPUT_HELPER_SLOW_EXIT status=124 after delivery: keys 1 -1' 1
stub hang 'echo "input[keys] +0.1s device created"; sleep 5'
check hang-before-delivery 124 'device created' 1
stub fail 'echo "pointer failed"; exit 3'
check failure 3 'pointer failed' 1
[[ -z $(ls "$tmp"/input-helper.* 2>/dev/null) ]] || { echo 'FAIL: temp files left behind'; exit 1; }
echo 'input tests passed'
