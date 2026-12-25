#!/usr/bin/env bash
# Offline check (no VM) of the debug os_log switch SUGARPLUM_HARNESS_OS_LOG_DEBUG: sugarplum-vm-os-log.sh gives
# OS_ACTIVITY_MODE=debug only for 1, the launchservicesd wrapper line and the RunningBoard env file line follow it, and
# every runner that starts a Mac app or daemon uses it (a launch line that forgot it would silently stay quiet).
# shellcheck disable=SC2016 # the greps look for literal $stage
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
fail() { echo "FAIL: $*" >&2; exit 1; }
helper=$here/sugarplum-vm-os-log.sh

for value in unset 0 '' yes 2; do
    if [[ $value == unset ]]; then unset SUGARPLUM_HARNESS_OS_LOG_DEBUG; else export SUGARPLUM_HARNESS_OS_LOG_DEBUG=$value; fi
    # shellcheck source=sugarplum-vm-os-log.sh
    source "$helper"
    ((${#os_log_env[@]} == 0)) || fail "'$value' turned the switch on: ${os_log_env[*]}"
    ((${#os_log_env[@]} == 0)) && [[ -z "${os_log_env[*]/#/export }" ]] || fail "'$value' left a wrapper line"
done
export SUGARPLUM_HARNESS_OS_LOG_DEBUG=1
# shellcheck source=sugarplum-vm-os-log.sh
source "$helper"
[[ ${os_log_env[*]} == OS_ACTIVITY_MODE=debug ]] || fail "1 gave: ${os_log_env[*]}"
# The same expression the launchservicesd wrapper uses (sugarplum-vm-apple-lsd.sh).
wrapper=$(printf '%s\n' 'export A=1' "${os_log_env[@]/#/export }" 'exec daemon')
[[ $wrapper == $'export A=1\nexport OS_ACTIVITY_MODE=debug\nexec daemon' ]] || fail "wrapper: $wrapper"
# And as an argument of `env`, as the app launch lines have it: the process sees it.
[[ $(env -i PATH="$PATH" "${os_log_env[@]}" printenv OS_ACTIVITY_MODE) == debug ]] || fail 'env did not pass it on'
export SUGARPLUM_HARNESS_OS_LOG_DEBUG=0
# shellcheck source=sugarplum-vm-os-log.sh
source "$helper"
[[ -z $(env -i PATH="$PATH" "${os_log_env[@]}" printenv OS_ACTIVITY_MODE || true) ]] || fail 'off still set it'
[[ $(printf '%s\n' "${os_log_env[@]/#/export }" | grep -c export || true) == 0 ]] || fail 'off still wrote a wrapper line'

# Every runner that launches a Mac app through `darling shell /usr/bin/env` or writes the daemon wrapper or the
# RunningBoard environment uses os_log_env, and sources the helper itself unless it is sourced by one that does.
for script in sugarplum-vm-apps.sh sugarplum-vm-paired-iokitd.sh sugarplum-vm-iosurface-wait.sh sugarplum-vm-finder.sh \
    sugarplum-vm-dock.sh sugarplum-vm-dock-launch.sh sugarplum-vm-dock-setup.sh \
    sugarplum-vm-apple-lsd.sh; do
    grep -q 'os_log_env' "$here/$script" || fail "$script does not use os_log_env"
    if [[ $script != sugarplum-vm-dock-launch.sh ]]; then
        grep -q 'source "$stage/sugarplum-vm-os-log.sh"' "$here/$script" || fail "$script does not source the helper"
    fi
done
# dock-launch gets the helper from apps.sh, which it sources. So does session-app, which starts its app with launch().
for script in sugarplum-vm-dock-launch.sh sugarplum-vm-session-app.sh; do
    grep -q 'source "$stage/sugarplum-vm-apps.sh"' "$here/$script" || fail "$script no longer sources apps.sh"
done
echo 'os-log: ok'
