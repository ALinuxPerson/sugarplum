#!/usr/bin/env bash
# Retry missing cache images and, optionally, framework binding failures.
# SUGARPLUM_HARNESS_IMAGES_APP=dock (default finder) probes sugarplum-vm-dock.sh and appends to dock-images.txt instead.
set -euo pipefail
case ${SUGARPLUM_HARNESS_IMAGES_APP:-finder} in
    finder) runner=sugarplum-vm-finder.sh list=finder-images.txt ;;
    dock) runner=sugarplum-vm-dock.sh list=dock-images.txt ;;
    *) echo "SUGARPLUM_HARNESS_IMAGES_APP must be finder or dock (got '${SUGARPLUM_HARNESS_IMAGES_APP}')" >&2; exit 2 ;;
esac
cd "$HOME/sugarplum-work/stage"
test -s sugarplum-cache-paths
for ((n=0; n<16; n++)); do
    rc=0
    output=$(bash "$runner") || rc=$?
    echo "$output"
    logs=$(sed -n 's/^LOGS=//p' <<< "$output")
    [[ $rc == 134 && -f $logs/app.log ]] || exit "$rc"
    trace=$logs/app.log
    if grep -q 'Reason: image not found' "$trace"; then
        path=$(sed -n 's/^dyld: Library not loaded: //p' "$trace")
    elif [[ ${SUGARPLUM_HARNESS_FINDER_BINDINGS:-0} == 1 ]] && grep -q '^dyld: Symbol not found:' "$trace"; then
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
    grep -Fxq "$path" sugarplum-cache-paths || exit "$rc"
    if [[ $path == /System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight ]]; then
        if [[ $list == finder-images.txt ]]; then
            echo "SkyLight, or a symbol in it, is missing although Finder runs on Apple's from the cache: see the dyld lines of $trace" >&2
            exit "$rc"
        fi
        echo "Missing symbol in our own SkyLight, a pinned build that gets no new exports (scripts/build-legacy-skylight.sh): move the app to Apple's SkyLight (goal 27)" >&2
        exit "$rc"
    fi
    if grep -Fxq "$path" config/cache-allowlists/calculator-boundary-selection.txt; then exit "$rc"; fi
    if grep -Fxq "$path" finder-images.txt 2>/dev/null; then exit "$rc"; fi
    if grep -Fxq "$path" dock-images.txt 2>/dev/null; then exit "$rc"; fi
    ((n < 15)) || exit "$rc"
    echo "$path" >> "$list"
done
