#!/usr/bin/env bash
# Check the database daemon independently of the launchservicesd process list.
# Also accepts completed apple-db run directories for offline replay. dock_loads counts a debug-level os_log message
# of Dock, which the Dock runner turns on for the Dock process in database runs (sugarplum-vm-dock.sh).
set -eu
run=${1:?Supply an apple-db run directory}
trace=$run/db-trace.log
stderr=$run/apple-db.stderr
test -s "$trace" && test -s "$stderr" || { echo 'Missing apple-db evidence' >&2; exit 1; }
starts=$(grep -acE '\[lsd \([0-9]+\)\].*lsd starting with schema' "$trace" || true)
loads=$(grep -acE '\[Dock \([0-9]+\)\].*Loaded LS database with sequence number' "$trace" || true)
failures=$(grep -acE '\[lsd \([0-9]+\)\].*(_LSSessionSave: error|Failed atomic move)' "$trace" || true)
registrations=$(grep -acE '\[lsd \([0-9]+\)\].*Error (-?[0-9]+ )?registering path /System/Applications/(Calculator|TextEdit)\.app:' "$trace" || true)
aborts=$(grep -acF '[crash_trace] signal=6 ' "$stderr" || true)
echo "DATABASE starts=$starts dock_loads=$loads save_errors=$failures aborts=$aborts registration_errors=$registrations"
[[ $starts == 1 && $loads -gt 0 && $failures == 0 && $aborts == 0 && $registrations == 0 ]]
