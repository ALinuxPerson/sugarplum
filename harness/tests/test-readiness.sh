#!/usr/bin/env bash
# Offline tests for startup deadlines and window selection. Requires Bash 5.
set -euo pipefail
# shellcheck source=harness/aqua-vm-readiness.sh
source "$(dirname "$0")/aqua-vm-readiness.sh"
name=calculator attempt=1 deadline=0
A4D_HARNESS_THERMAL_STREAM=0
startup_budget "$name" "$attempt"
[[ $deadline == 35 ]]
A4D_HARNESS_THERMAL_STREAM=1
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
frame='OP_FLUSH.*size=232x321'
first_line=3
cat > "$ws" <<'LOG'
OP_CREATE pid=130 wid=100
OP_FLUSH pid=130 wid=100 size=232x321
OP_CREATE pid=130 wid=101
OP_FLUSH pid=130 wid=100 size=232x321
OP_CREATE pid=84 wid=101
OP_FLUSH pid=84 wid=101 size=232x321
OP_FLUSH pid=130 wid=101 size=326x215
LOG
if ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"; then exit 1; fi
echo 'OP_FLUSH pid=130 wid=101 size=232x321' >> "$ws"
[[ $(ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame") == '130 101' ]]
echo 'OP_RELEASE pid=130 wid=101' >> "$ws"
if ready_window "$app_name" "$attempt_dir" "$ws" "$first_line" "$frame"; then exit 1; fi
echo 'Startup deadline and window selection tests passed.'
