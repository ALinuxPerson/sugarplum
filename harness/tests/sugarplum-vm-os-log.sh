#!/usr/bin/env bash
# Sourced by the runners: os_log_env is the environment that turns on debug-level os_log in a Mac process, for the
# `darling shell /usr/bin/env ...` lines that start apps and for the wrapper that starts Apple's launchservicesd.
# SUGARPLUM_HARNESS_OS_LOG_DEBUG=1 gives (OS_ACTIVITY_MODE=debug), which libdarling_crash_trace.dylib reads; unset or
# anything else gives an empty array, so debug-level messages stay dropped as on macOS. Use it as "${os_log_env[@]}".
# shellcheck disable=SC2034 # used by the scripts that source this file
os_log_env=()
if [[ ${SUGARPLUM_HARNESS_OS_LOG_DEBUG:-0} == 1 ]]; then
    os_log_env=(OS_ACTIVITY_MODE=debug)
fi
