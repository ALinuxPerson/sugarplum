#!/usr/bin/env bash
# SUGARPLUM_HARNESS_BACKEND=drm (and SUGARPLUM_HARNESS_VT) are forwarded to the VM runners.
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
case ${1:-paired} in
    apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-suite|apple-lifecycle|apple-bundles|apple-db|apple-icons)
        set -- "${1#apple-}" ;;
esac
stage="\$HOME/sugarplum-work/stage"
native="bash $stage/sugarplum-vm-apple-lsd.sh native-events"
finder="bash $stage/sugarplum-vm-apple-lsd.sh ${1:-finder}"
dock="bash $stage/sugarplum-vm-apple-lsd.sh dock"
suite="bash $stage/sugarplum-vm-startup-suite.sh --apple-lsd"
case ${1:-paired} in
    menus)
        export SUGARPLUM_HARNESS_BACKEND=drm
        command="SUGARPLUM_HARNESS_MODE=menus SUGARPLUM_HARNESS_FINDER_INPUT=1 SUGARPLUM_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    menu-perf)
        export SUGARPLUM_HARNESS_BACKEND=drm
        command="SUGARPLUM_HARNESS_MODE=menu-perf SUGARPLUM_HARNESS_FINDER_INPUT=1 SUGARPLUM_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    finder-folder|finder-browse)
        goto=
        if [[ -n ${SUGARPLUM_HARNESS_GOTO_PATH:-} ]]; then goto="SUGARPLUM_HARNESS_GOTO_PATH=$(printf %q "$SUGARPLUM_HARNESS_GOTO_PATH") "; fi
        trace=
        if [[ ${SUGARPLUM_HARNESS_FINDER_BINDING_TRACE:-0} == 1 ]]; then trace='SUGARPLUM_HARNESS_FINDER_BINDING_TRACE=1 '; fi
        browse=
        if [[ $1 == finder-browse ]]; then
            browse='SUGARPLUM_HARNESS_FINDER_BROWSE=1 '
            if [[ -n ${SUGARPLUM_HARNESS_FINDER_ALPHA_POINT:-} ]]; then
                browse+="SUGARPLUM_HARNESS_FINDER_ALPHA_POINT=$(printf %q "$SUGARPLUM_HARNESS_FINDER_ALPHA_POINT") "
            fi
            if [[ -n ${SUGARPLUM_HARNESS_FINDER_BROWSE_ARROW:-} ]]; then
                browse+="SUGARPLUM_HARNESS_FINDER_BROWSE_ARROW=$(printf %q "$SUGARPLUM_HARNESS_FINDER_BROWSE_ARROW") "
            fi
        fi
        command="${goto}${trace}${browse}SUGARPLUM_HARNESS_FINDER_INPUT=1 SUGARPLUM_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    dock)
        export SUGARPLUM_HARNESS_BACKEND=drm
        command=$dock ;;
    finder) command="SUGARPLUM_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    systemuiserver|controlcenter)
        menu_extra=${SUGARPLUM_HARNESS_MENU_EXTRA:-both}
        if [[ $1 == controlcenter ]]; then menu_extra=both; fi
        case $menu_extra in
            both) bundle_names=(Eject TimeMachine) ;;
            eject) bundle_names=(Eject) ;;
            timemachine) bundle_names=(TimeMachine) ;;
            *) echo "Unsupported SUGARPLUM_HARNESS_MENU_EXTRA: $menu_extra (expected both, eject or timemachine)" >&2; exit 2 ;;
        esac
        root=$(cd "$here/../.." && pwd)
        media="$root/media/20G1443"
        core=System/Library/CoreServices
        bundles=()
        for bundle_name in "${bundle_names[@]}"; do
            extra_bundle="$media/menu-extras/20G1443__MacOS/$core/Menu Extras/$bundle_name.menu"
            if [[ ! -s $extra_bundle/Contents/MacOS/$bundle_name ]]; then
                "$here/../tools/extract-finder-icons.sh" --menu-extra "$bundle_name"
            fi
            bundles+=("$extra_bundle")
        done
        "$here/vm-scp.sh" -r "$media/root/$core/SystemUIServer.app" "${bundles[@]}" \
            "$root/config/cache-allowlists/systemuiserver-images.txt" vm:sugarplum-work/stage/ || exit 1
        session="bash $stage/sugarplum-vm-sddm-session.sh"
        if [[ $1 == controlcenter ]]; then
            "$here/vm-scp.sh" -r "$media/root/$core/ControlCenter.app" \
                "$root/config/cache-allowlists/controlcenter-images.txt" vm:sugarplum-work/stage/ || exit 1
        fi
        command="$session install && SUGARPLUM_HARNESS_MENU_EXTRA=$(printf %q "$menu_extra") $session $1" ;;
    desktop-session)
        session="bash $stage/sugarplum-vm-sddm-session.sh"
        command="$session install && $session desktop && $session desktop" ;;
    sddm-session) command="bash $stage/sugarplum-vm-sddm-session.sh install && bash $stage/sugarplum-vm-sddm-session.sh check" ;;
    drm-smoke) command='bash ~/sugarplum-work/stage/sugarplum-vm-drm-smoke.sh' ;;
    lifecycle|bundles|db|icons|dock-launch)
        export SUGARPLUM_HARNESS_BACKEND=drm
        command="bash $stage/sugarplum-vm-apple-lsd.sh $1" ;;
    suite) command=$suite ;;
    paired|calculator|layout-de) command="SUGARPLUM_HARNESS_MODE=${1:-paired} $native" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|finder|finder-folder|finder-browse|menus|menu-perf|dock|lifecycle|bundles|db|icons|dock-launch|suite|drm-smoke|sddm-session|desktop-session|systemuiserver|controlcenter|apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-lifecycle|apple-bundles|apple-db|apple-icons|apple-suite]" >&2; exit 2 ;;
esac
# Forward the compositor backend and scale selection (SUGARPLUM_HARNESS_BACKEND=drm just vm-test calculator).
for name in SUGARPLUM_HARNESS_BACKEND SUGARPLUM_HARNESS_APP_LOG SUGARPLUM_HARNESS_VT SUGARPLUM_HARNESS_DOCK_TIMEOUT SUGARPLUM_HARNESS_DOCK_SWEEP SUGARPLUM_HARNESS_MENU_EXTRA SUGARPLUM_HARNESS_MENU_PERF_ROUNDS SUGARPLUM_HARNESS_MENU_PERF_RAPID_REPEATS SUGARPLUM_HARNESS_MENU_PERF_RAPID_GAP SUGARPLUM_HARNESS_MENU_PERF_SWEEP_SECONDS SUGARPLUM_HARNESS_MENU_OPEN_BUDGET_MS SUGARPLUM_HARNESS_MENU_SWITCH_BUDGET_MS SUGARPLUM_HARNESS_MENU_GAP_BUDGET_MS SUGARPLUM_WINDOWSERVER_SCALE; do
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
done | "$here/vm-ssh.sh" "exec 3<&0 </dev/null; export SUGARPLUM_HARNESS_THERMAL_STREAM=1; $command"
