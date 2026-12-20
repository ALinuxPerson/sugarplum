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
echo 'vm-forward: ok'
