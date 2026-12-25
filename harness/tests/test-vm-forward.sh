#!/usr/bin/env bash
# Offline check (no VM) of vm_forward_env in harness/vm/vm-forward.sh: a forwarded variable is in the environment of every
# command of a remote line like `install && check`, with odd values (spaces, quotes, a dollar sign) intact, and unset or
# empty variables are not forwarded.
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=harness/vm/vm-forward.sh
. "$here/../vm/vm-forward.sh"
fail() { echo "FAIL: $*" >&2; exit 1; }

unset "${vm_forward_names[@]}"
[[ $(vm_forward_env 'true && true') == 'true && true' ]] || fail 'nothing is set, so nothing is prefixed'

export SUGARPLUM_HARNESS_PIXEL_REPORT=1
export SUGARPLUM_HARNESS_APP_LOG="a=b,c::d=debug \"q\" \$HOME 'x'"
export SUGARPLUM_HARNESS_VT=
line=$(vm_forward_env 'printenv SUGARPLUM_HARNESS_PIXEL_REPORT && printenv SUGARPLUM_HARNESS_APP_LOG && env | grep -c ^SUGARPLUM_HARNESS_VT= || true')
# Run it in a clean environment, as the remote shell would.
out=$(env -i PATH="$PATH" HOME=/nonexistent bash -c "$line")
want=$'1\na=b,c::d=debug "q" $HOME '"'x'"$'\n0'
[[ $out == "$want" ]] || fail "got: $out"
# Every command of the line has them, not only the first.
out=$(env -i PATH="$PATH" bash -c "$(vm_forward_env 'true && printenv SUGARPLUM_HARNESS_PIXEL_REPORT')")
[[ $out == 1 ]] || fail 'the second command of a line lacks the variable'
[[ " ${vm_forward_names[*]} " == *' SUGARPLUM_HARNESS_DOCK_MINIMIZE '* ]] || fail 'the dock minimize switch is not forwarded'
# The debug os_log switch is forwarded, whatever its value, so the runners decide what 0 means.
[[ " ${vm_forward_names[*]} " == *' SUGARPLUM_HARNESS_OS_LOG_DEBUG '* ]] || fail 'the os_log debug switch is not forwarded'
out=$(env -i PATH="$PATH" SUGARPLUM_HARNESS_OS_LOG_DEBUG=1 bash -c "$(SUGARPLUM_HARNESS_OS_LOG_DEBUG=1 vm_forward_env 'printenv SUGARPLUM_HARNESS_OS_LOG_DEBUG')")
[[ $out == 1 ]] || fail 'the os_log debug switch did not arrive'
# So is the keyboard layout. layout-de and suite still choose their own.
[[ " ${vm_forward_names[*]} " == *' SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT '* ]] || fail 'the keyboard layout is not forwarded'
layout_of() { # COMMAND: what it prints with fr forwarded
    env -i PATH="$PATH" bash -c "$(SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=fr vm_forward_env "$1")"
}
native_layout=$(sed -n '/^keyboard_layout=/p;/^if .*; then keyboard_layout=de; fi$/p' "$here/sugarplum-vm-native-events.sh")
[[ $(layout_of "mode=calculator; $native_layout; echo \$keyboard_layout") == fr ]] || fail 'calculator does not get the forwarded layout'
[[ $(layout_of "mode=layout-de; $native_layout; echo \$keyboard_layout") == de ]] || fail 'layout-de does not choose its own layout'
suite_layout=$(grep '^export .*SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT=' "$here/sugarplum-vm-startup-suite.sh") || fail 'suite does not set a layout'
[[ $(layout_of "$suite_layout; printenv SUGARPLUM_WINDOWSERVER_KEYBOARD_LAYOUT") == us ]] || fail 'suite does not choose its own layout'
# The Darling-side tracer switch and its four settings are forwarded.
for name in SKYLIGHT_TRACE TRACE_BACKTRACE TRACE_FILTER TRACE_SKIP TRACE_MAX_CALLS; do
    [[ " ${vm_forward_names[*]} " == *" SUGARPLUM_HARNESS_$name "* ]] || fail "SUGARPLUM_HARNESS_$name is not forwarded"
done
out=$(env -i PATH="$PATH" bash -c "$(SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1 SUGARPLUM_HARNESS_TRACE_FILTER='a,b' vm_forward_env 'printenv SUGARPLUM_HARNESS_SKYLIGHT_TRACE && printenv SUGARPLUM_HARNESS_TRACE_FILTER')")
[[ $out == $'1\na,b' ]] || fail "tracer variables did not arrive: $out"
# The opt-in compositor exit step of calculator is forwarded.
[[ " ${vm_forward_names[*]} " == *' SUGARPLUM_HARNESS_COMPOSITOR_EXIT '* ]] || fail 'the compositor exit switch is not forwarded'
out=$(env -i PATH="$PATH" bash -c "$(SUGARPLUM_HARNESS_COMPOSITOR_EXIT=1 vm_forward_env 'printenv SUGARPLUM_HARNESS_COMPOSITOR_EXIT')")
[[ $out == 1 ]] || fail 'the compositor exit switch did not arrive'
echo 'vm-forward: ok'
