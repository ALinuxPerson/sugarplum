#!/usr/bin/env bash
# Retry missing cache images and, optionally, framework binding failures.
set -euo pipefail
cd "$HOME/aqua4darling-work/stage"
test -s a4d-cache-paths
for ((n=0; n<16; n++)); do
    rc=0
    output=$(bash aqua-vm-finder.sh) || rc=$?
    echo "$output"
    logs=$(sed -n 's/^LOGS=//p' <<< "$output")
    [[ $rc == 134 && -f $logs/app.log ]] || exit "$rc"
    trace=$logs/app.log
    if grep -q 'Reason: image not found' "$trace"; then
        path=$(sed -n 's/^dyld: Library not loaded: //p' "$trace")
    elif [[ ${A4D_HARNESS_FINDER_BINDINGS:-0} == 1 ]] && grep -q '^dyld: Symbol not found:' "$trace"; then
        # The abort payload repeats dyld's report. Read only the first one.
        path=$(sed -n '/^  Expected in: /{s///;p;q;}' "$trace")
        # Darling frameworks may import NSError from the already selected
        # CoreFoundation. In that case switch the importing framework.
        if [[ $path == /System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation ]] &&
            grep -Fxq "dyld: Symbol not found: _OBJC_CLASS_\$_NSError" "$trace"; then
            path=$(sed -n '/^  Referenced from: /{s///;s/ (which was built for .*//;p;q;}' "$trace")
        fi
        [[ $path == /System/Library/Frameworks/* || $path == /System/Library/PrivateFrameworks/* ]] || exit "$rc"
    else
        exit "$rc"
    fi
    [[ -n $path && $path != *$'\n'* ]] || exit "$rc"
    grep -Fxq "$path" a4d-cache-paths || exit "$rc"
    if grep -Fxq "$path" dist/experiments/big-sur-cache/calculator-boundary-selection.txt; then exit "$rc"; fi
    if grep -Fxq "$path" finder-images.txt 2>/dev/null; then exit "$rc"; fi
    ((n < 15)) || exit "$rc"
    echo "$path" >> finder-images.txt
done
