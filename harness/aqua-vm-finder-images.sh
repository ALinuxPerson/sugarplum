#!/usr/bin/env bash
# Retry only missing images named by dyld and present in the pinned cache index.
set -euo pipefail
cd "$HOME/aqua4darling-work/stage"
test -s a4d-cache-paths
for ((n=0; n<16; n++)); do
    rc=0
    output=$(bash aqua-vm-finder.sh) || rc=$?
    echo "$output"
    logs=$(sed -n 's/^LOGS=//p' <<< "$output")
    [[ $rc == 134 && -f $logs/app.log ]] || exit "$rc"
    grep -q 'Reason: image not found' "$logs/app.log" || exit "$rc"
    path=$(sed -n 's/^dyld: Library not loaded: //p' "$logs/app.log")
    [[ -n $path && $path != *$'\n'* ]] || exit "$rc"
    grep -Fxq "$path" a4d-cache-paths || exit "$rc"
    if grep -Fxq "$path" finder-images.txt 2>/dev/null; then exit "$rc"; fi
    ((n < 15)) || exit "$rc"
    echo "$path" >> finder-images.txt
done
