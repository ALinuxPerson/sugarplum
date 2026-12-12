#!/usr/bin/env bash
# AQUA_BACKEND=drm (and AQUA_VT) are forwarded to the VM runners.
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
case ${1:-paired} in
    finder-folder|finder-browse)
        goto=
        if [[ -n ${GOTO_PATH:-} ]]; then goto="GOTO_PATH=$(printf %q "$GOTO_PATH") "; fi
        trace=
        if [[ ${FINDER_BINDING_TRACE:-0} == 1 ]]; then trace='FINDER_BINDING_TRACE=1 '; fi
        browse=
        if [[ $1 == finder-browse ]]; then
            browse='FINDER_BROWSE=1 '
            if [[ -n ${FINDER_ALPHA_POINT:-} ]]; then
                browse+="FINDER_ALPHA_POINT=$(printf %q "$FINDER_ALPHA_POINT") "
            fi
            if [[ -n ${FINDER_BROWSE_ARROW:-} ]]; then
                browse+="FINDER_BROWSE_ARROW=$(printf %q "$FINDER_BROWSE_ARROW") "
            fi
        fi
        command="${goto}${trace}${browse}FINDER_INPUT=1 CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh" ;;
    finder) command='CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh' ;;
    drm-smoke) command='bash ~/aqua4darling-work/stage/aqua-vm-drm-smoke.sh' ;;
    suite) command='bash ~/aqua4darling-work/stage/aqua-vm-startup-suite.sh' ;;
    direct) command='AQUA_EVENT_PATH=direct bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh' ;;
    paired|calculator|layout-de) command="MODE=${1:-paired} bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|direct|finder|finder-folder|finder-browse|suite|drm-smoke]" >&2; exit 2 ;;
esac
# Forward the compositor backend selection (AQUA_BACKEND=drm just vm-test calculator).
for name in AQUA_BACKEND AQUA_VT; do
    if [[ -n ${!name:-} ]]; then command="$name=$(printf %q "${!name}") $command"; fi
done
if [[ $(uname -s) != Darwin ]]; then
    exec "$here/vm-ssh.sh" "$command"
fi
# Redirect stdin away from the tested programs. SSH closing the pipe ends the sampler.
while :; do
    state=$("$here/host-thermal.sh" --level) || state=unknown
    printf '%s\n' "$state" || break
    sleep 3
done | "$here/vm-ssh.sh" "exec 3<&0 </dev/null; export AQUA_THERMAL_STREAM=1; $command"
