#!/usr/bin/env bash
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
case ${1:-paired} in
    finder-folder)
        goto=
        if [[ -n ${GOTO_PATH:-} ]]; then goto="GOTO_PATH=$(printf %q "$GOTO_PATH") "; fi
        trace=
        if [[ ${FINDER_BINDING_TRACE:-0} == 1 ]]; then trace='FINDER_BINDING_TRACE=1 '; fi
        command="${goto}${trace}FINDER_INPUT=1 CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh" ;;
    finder) command='CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh' ;;
    suite) command='bash ~/aqua4darling-work/stage/aqua-vm-startup-suite.sh' ;;
    direct) command='AQUA_EVENT_PATH=direct bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh' ;;
    paired|calculator|layout-de) command="MODE=${1:-paired} bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|direct|finder|finder-folder|suite]" >&2; exit 2 ;;
esac
if [[ $(uname -s) != Darwin ]]; then
    exec "$here/vm-ssh.sh" "$command"
fi
# Redirect stdin away from the tested programs. SSH closing the pipe ends the sampler.
while :; do
    state=$(osascript -l JavaScript -e 'ObjC.import("Foundation"); $.NSProcessInfo.processInfo.thermalState' 2>/dev/null) || state=unknown
    printf '%s\n' "$state" || break
    sleep 3
done | "$here/vm-ssh.sh" "exec 3<&0 </dev/null; export AQUA_THERMAL_STREAM=1; $command"
