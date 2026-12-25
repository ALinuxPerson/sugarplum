#!/usr/bin/env bash
# Check both service starts and that Dock's icons for Calculator and TextEdit come from the icon store or go into it.
# Rendering needs separate frame checks. The runner writes to icon-store.txt what the store was before Dock started:
#  - warm (also a run directory without the file): Dock's lookup must find both apps' icons in the store;
#  - cold (no index yet, a new prefix): Dock looks each app up only once, so that lookup misses. The agent must then generate
#    the app's icon and add it to the store, where the next run finds it.
# The services log their announcements and the steps of the store at debug level (sugarplum-vm-icons.sh turns it on).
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
store=warm
if [[ -f $run/icon-store.txt ]]; then store=$(< "$run/icon-store.txt"); fi
[[ $store == warm || $store == cold ]] || { echo "Unknown icon store state '$store'" >&2; exit 1; }
echo "ICONS store=$store"
# Correlate the sequential Dock lookups, and the agent's steps for one icon, ignoring interleaved logs. The lines after
# "Generated image" name only a UUID, so that line decides whose icon it is. Custom and tag icons belong to no app.
awk -v store="$store" '
function app_of(line) {
    if (line !~ /<ISBundleIcon: /) return ""
    if (line ~ /\/System\/Applications\/Calculator[.]app\//) return "Calculator"
    if (line ~ /\/System\/Applications\/TextEdit[.]app\//) return "TextEdit"
    return ""
}
/\[Dock \([0-9]+\)\]: com.apple.iconservices\// {
    if (/STORE_LOOKUP: /) app = app_of($0)
    else if (/STORE_LOOKUP_RESULT: /) {
        if (app != "") {
            if (/STORE_LOOKUP_RESULT: found/) hits[app]++
            else if (/STORE_LOOKUP_RESULT: not-found/) misses[app]++
        }
        app = ""
    }
}
/\[iconservicesagent \([0-9]+\)\]: com.apple.iconservices\// {
    if (/ISA_GENERATEING_IMAGE for /) {
        # Only an icon that Dock has already missed counts.
        icon = app_of($0)
        if (icon != "" && misses[icon]) asked[icon] = 1
    } else if (/Generated image for icon /) {
        icon = app_of($0)
        generated = (icon != "" && asked[icon]) ? icon : ""
        if (generated != "") images[generated]++
    } else if (/Failed to generate data with error/) {
        generated = ""
    } else if (/ADDING_NEW_STORE_ENTRY with UUID: /) {
        if (generated != "") entry[$NF] = generated
        generated = ""
    } else if (/Returning data with UUID: /) {
        returned = entry[$NF]
    } else if (/ADDED_INDEX_ITEM: /) {
        if (returned != "") stored[returned]++
        returned = ""
    }
}
END {
    printf "ICONS Dock cache hits Calculator=%d TextEdit=%d\n", hits["Calculator"], hits["TextEdit"]
    printf "ICONS Dock cache misses Calculator=%d TextEdit=%d\n", misses["Calculator"], misses["TextEdit"]
    if (store == "warm") exit !(hits["Calculator"] && hits["TextEdit"])
    printf "ICONS agent generated Calculator=%d TextEdit=%d\n", images["Calculator"], images["TextEdit"]
    printf "ICONS agent stored Calculator=%d TextEdit=%d\n", stored["Calculator"], stored["TextEdit"]
    exit !(stored["Calculator"] && stored["TextEdit"])
}' "$trace"
