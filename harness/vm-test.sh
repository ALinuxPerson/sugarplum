#!/usr/bin/env bash
# A4D_HARNESS_BACKEND=drm (and A4D_HARNESS_VT) are forwarded to the VM runners.
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
apple_mode=
case ${1:-paired} in
    apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock)
        apple_mode=${1#apple-}
        set -- "$apple_mode" ;;
esac
case ${1:-paired} in
    menus)
        export A4D_HARNESS_BACKEND=drm
        command='A4D_HARNESS_MODE=menus A4D_HARNESS_FINDER_INPUT=1 A4D_HARNESS_CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh' ;;
    finder-folder|finder-browse)
        goto=
        if [[ -n ${A4D_HARNESS_GOTO_PATH:-} ]]; then goto="A4D_HARNESS_GOTO_PATH=$(printf %q "$A4D_HARNESS_GOTO_PATH") "; fi
        trace=
        if [[ ${A4D_HARNESS_FINDER_BINDING_TRACE:-0} == 1 ]]; then trace='A4D_HARNESS_FINDER_BINDING_TRACE=1 '; fi
        browse=
        if [[ $1 == finder-browse ]]; then
            browse='A4D_HARNESS_FINDER_BROWSE=1 '
            if [[ -n ${A4D_HARNESS_FINDER_ALPHA_POINT:-} ]]; then
                browse+="A4D_HARNESS_FINDER_ALPHA_POINT=$(printf %q "$A4D_HARNESS_FINDER_ALPHA_POINT") "
            fi
            if [[ -n ${A4D_HARNESS_FINDER_BROWSE_ARROW:-} ]]; then
                browse+="A4D_HARNESS_FINDER_BROWSE_ARROW=$(printf %q "$A4D_HARNESS_FINDER_BROWSE_ARROW") "
            fi
        fi
        command="${goto}${trace}${browse}A4D_HARNESS_FINDER_INPUT=1 A4D_HARNESS_CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh" ;;
    dock)
        export A4D_HARNESS_BACKEND=drm
        command='bash ~/aqua4darling-work/stage/aqua-vm-dock.sh' ;;
    finder) command='A4D_HARNESS_CHECK_FREADLINK=1 bash ~/aqua4darling-work/stage/aqua-vm-finder.sh' ;;
    sddm-session) command='bash ~/aqua4darling-work/stage/aqua-vm-sddm-session.sh install && bash ~/aqua4darling-work/stage/aqua-vm-sddm-session.sh check' ;;
    drm-smoke) command='bash ~/aqua4darling-work/stage/aqua-vm-drm-smoke.sh' ;;
    apple-lifecycle|apple-bundles|apple-db|apple-icons)
        export A4D_HARNESS_BACKEND=drm
        command="bash ~/aqua4darling-work/stage/aqua-vm-apple-lsd.sh ${1#apple-}" ;;
    apple-suite) command='bash ~/aqua4darling-work/stage/aqua-vm-startup-suite.sh --apple-lsd' ;;
    suite) command='bash ~/aqua4darling-work/stage/aqua-vm-startup-suite.sh' ;;
    direct) command='A4D_SKYLIGHT_EVENT_PATH=direct bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh' ;;
    paired|calculator|layout-de) command="A4D_HARNESS_MODE=${1:-paired} bash ~/aqua4darling-work/stage/aqua-vm-native-events.sh" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|direct|finder|finder-folder|finder-browse|menus|dock|suite|drm-smoke|sddm-session|apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-lifecycle|apple-bundles|apple-db|apple-icons|apple-suite]" >&2; exit 2 ;;
esac
if [[ -n $apple_mode ]]; then
    command="${command%/*}/aqua-vm-apple-lsd.sh $apple_mode"
fi
# Forward the compositor backend selection (A4D_HARNESS_BACKEND=drm just vm-test calculator).
for name in A4D_HARNESS_BACKEND A4D_HARNESS_VT A4D_HARNESS_DOCK_TIMEOUT; do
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
done | "$here/vm-ssh.sh" "exec 3<&0 </dev/null; export A4D_HARNESS_THERMAL_STREAM=1; $command"
