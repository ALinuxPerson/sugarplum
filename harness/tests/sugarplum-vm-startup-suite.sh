#!/usr/bin/env bash
# Run the roadmap controls sequentially without hiding a failed first launch.
set -euo pipefail
work=$HOME/sugarplum-work
export SUGARPLUM_HARNESS_ATTEMPTS=1 SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=us
summary=$(mktemp "$work/logs/startup-suite.XXXXXX")
echo "SUMMARY=$summary"
exec > >(tee "$summary") 2>&1
runner=$work/stage/sugarplum-vm-native-events.sh
if [[ ${1:-} == --apple-lsd ]]; then
    runner=$work/stage/sugarplum-vm-apple-lsd.sh
    sha256sum "$work/stage/apple-lsd/"{SkyLight,launchservicesd,RunningBoard,libapple-lsd-shim.dylib}
fi
for test in calculator paired layout-de; do
    count=1
    export SUGARPLUM_HARNESS_MODE=$test
    case $test in
        calculator|paired) count=10 ;;
    esac
    for ((n=1; n<=count; n++)); do
        echo "CONTROL=$test RUN=$n"
        bash "$runner"
    done
done
echo 'All input sequences completed. Inspect the screenshots for results.'
