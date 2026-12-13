#!/usr/bin/env bash
# Check both service starts and Dock cache hits. Rendering needs separate frame checks.
set -eu
run=${1:?Supply an apple-icons run directory}
trace=$run/icons.log
test -s "$trace"
for job in iconservicesd iconservicesagent; do
    service=com.apple.iconservices
    if [[ $job == iconservicesd ]]; then service+=.store; fi
    stderr=$run/$job.stderr
    test -s "$stderr" || { echo "Missing $job stderr" >&2; exit 1; }
    starts=$(grep -ac "^Starting /System/Library/CoreServices/$job " "$stderr" || true)
    ready=$(grep -aF "[$job (" "$trace" | grep -acF "service with name: $service" || true)
    echo "ICONS job=$job starts=$starts service_announcements=$ready"
    [[ $starts == 1 && $ready == 1 ]]
    if grep -aqF '[crash_trace] signal=' "$stderr"; then exit 1; fi
done
# Correlate the sequential Dock lookups, ignoring interleaved daemon logs.
awk '
/\[Dock \([0-9]+\)\]: com.apple.iconservices\// {
    if (/STORE_LOOKUP: /) {
        app = ""
        if (/\/System\/Applications\/Calculator[.]app\//) app = "Calculator"
        if (/\/System\/Applications\/TextEdit[.]app\//) app = "TextEdit"
    } else if (/STORE_LOOKUP_RESULT: /) {
        if (app != "" && /STORE_LOOKUP_RESULT: found/) hits[app]++
        app = ""
    }
}
END {
    printf "ICONS Dock cache hits Calculator=%d TextEdit=%d\n", hits["Calculator"], hits["TextEdit"]
    exit !(hits["Calculator"] && hits["TextEdit"])
}' "$trace"
