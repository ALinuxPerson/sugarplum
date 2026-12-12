#!/usr/bin/env bash
# Run the roadmap controls sequentially without hiding a failed first launch.
set -euo pipefail
work=$HOME/aqua4darling-work
export AQUA_ATTEMPTS=1 AQUA_KEYBOARD_LAYOUT=us
summary=$(mktemp "$work/logs/startup-suite.XXXXXX")
echo "SUMMARY=$summary"
exec > >(tee "$summary") 2>&1
for test in calculator paired layout-de direct; do
    count=1
    export MODE=$test AQUA_EVENT_PATH=native
    case $test in
        calculator|paired) count=10 ;;
        direct) MODE=paired; AQUA_EVENT_PATH=direct ;;
    esac
    for ((n=1; n<=count; n++)); do
        echo "CONTROL=$test RUN=$n"
        bash "$work/stage/aqua-vm-native-events.sh"
    done
done
echo 'All input sequences completed. Inspect the screenshots for results.'
