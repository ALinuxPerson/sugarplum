#!/usr/bin/env bash
# Offline tests for startup deadlines and window selection. Requires Bash 5.
set -euo pipefail
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$(dirname "$0")/sugarplum-vm-readiness.sh"
name=calculator attempt=1 deadline=0
SUGARPLUM_HARNESS_THERMAL_STREAM=0
startup_budget "$name" "$attempt"
[[ $deadline == 35 ]]
SUGARPLUM_HARNESS_THERMAL_STREAM=1
startup_budget "$name" "$attempt" 3<<<1
[[ $deadline == 45 ]]
startup_budget "$name" "$attempt" 3<<<2
[[ $deadline == 60 ]]
startup_budget "$name" "$attempt" 3<<<3
[[ $deadline == 90 ]]
startup_budget "$name" "$attempt" 3<<<0
[[ $deadline == 90 ]]
deadline=0
startup_budget "$name" "$attempt" 3</dev/null
[[ $deadline == 35 && $thermal_state == nominal ]]
deadline=0
startup_budget "$name" "$attempt" 3<<<unknown
[[ $deadline == 35 && $thermal_state == unknown ]]

attempt_dir=$(mktemp -d)
ws=$attempt_dir/wayland.log
trap 'rm -f "$ws" "$attempt_dir/app.log"; rmdir "$attempt_dir"' EXIT
app_name=Calculator
echo '2026-12-11 23:17:22.582 Calculator[130:130] XType' > "$attempt_dir/app.log"
frame='window flushed.*size=232x321'
first_line=3
cat > "$ws" <<'LOG'
window created pid=130 wid=100
window flushed pid=130 wid=100 size=232x321
window created pid=130 wid=101
window flushed pid=130 wid=100 size=232x321
window created pid=84 wid=101
window flushed pid=84 wid=101 size=232x321
window flushed pid=130 wid=101 size=326x215
LOG
if ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"; then exit 1; fi
echo 'window flushed pid=130 wid=101 size=232x321' >> "$ws"
[[ $(ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame") == '130 101' ]]
echo 'window released pid=130 wid=101' >> "$ws"
if ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"; then exit 1; fi
echo 'Startup deadline and window selection tests passed.'
