#!/usr/bin/env bash
# Run the roadmap controls sequentially without hiding a failed first launch.
set -euo pipefail
work=$HOME/aqua4darling-work
export A4D_HARNESS_ATTEMPTS=1 A4D_WINDOWSERVER_KEYBOARD_LAYOUT=us
summary=$(mktemp "$work/logs/startup-suite.XXXXXX")
echo "SUMMARY=$summary"
exec > >(tee "$summary") 2>&1
runner=$work/stage/aqua-vm-native-events.sh
if [[ ${1:-} == --apple-lsd ]]; then
    runner=$work/stage/aqua-vm-apple-lsd.sh
    sha256sum "$work/stage/apple-lsd/"{SkyLight,launchservicesd,RunningBoard,libapple-lsd-shim.dylib}
fi
for test in calculator paired layout-de direct; do
    count=1
    export A4D_HARNESS_MODE=$test A4D_SKYLIGHT_EVENT_PATH=native
    case $test in
        calculator|paired) count=10 ;;
        direct) A4D_HARNESS_MODE=paired; A4D_SKYLIGHT_EVENT_PATH=direct ;;
    esac
    for ((n=1; n<=count; n++)); do
        echo "CONTROL=$test RUN=$n"
        bash "$runner"
    done
done
echo 'All input sequences completed. Inspect the screenshots for results.'
