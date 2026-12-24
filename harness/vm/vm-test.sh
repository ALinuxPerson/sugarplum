#!/usr/bin/env bash
# `just vm-test MODE`: builds what is out of date with the working tree, copies what differs to the VM (vm-current.sh), then
# runs MODE there. No build, vm-stage or deploy is needed before it, and a failed build or copy ends it before the test. The
# runner fails if the files or the running compositor are not the ones staged here (sugarplum-vm-binaries.sh).
# SUGARPLUM_HARNESS_WINDOWSERVER_BIN=PATH tests another compositor on purpose, a file on this Mac; the run then says
# `NOT THE CURRENT TREE`. It cannot reach the modes whose compositor SDDM starts.
# SUGARPLUM_HARNESS_BACKEND=drm (and SUGARPLUM_HARNESS_VT) are forwarded to the VM runners.
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
# shellcheck source=vm-current.sh
. "$here/vm-current.sh"
case ${1:-paired} in
    apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-suite|apple-lifecycle|apple-bundles|apple-db|apple-icons)
        set -- "${1#apple-}" ;;
esac
stage="\$HOME/sugarplum-work/stage"
native="bash $stage/sugarplum-vm-apple-lsd.sh native-events"
finder="bash $stage/sugarplum-vm-apple-lsd.sh ${1:-finder}"
dock="bash $stage/sugarplum-vm-apple-lsd.sh dock"
suite="bash $stage/sugarplum-vm-startup-suite.sh"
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
        "$here/vm-scp.sh" -r "$media/root/$core/SystemUIServer.app" "${bundles[@]}" vm:sugarplum-work/stage/ || exit 1
        session="bash $stage/sugarplum-vm-sddm-session.sh"
        if [[ $1 == controlcenter ]]; then
            "$here/vm-scp.sh" -r "$media/root/$core/ControlCenter.app" vm:sugarplum-work/stage/ || exit 1
        fi
        command="$session install && SUGARPLUM_HARNESS_MENU_EXTRA=$(printf %q "$menu_extra") $session $1" ;;
    desktop-session)
        session="bash $stage/sugarplum-vm-sddm-session.sh"
        command="$session install && $session desktop && $session desktop" ;;
    sddm-session) command="bash $stage/sugarplum-vm-sddm-session.sh install && bash $stage/sugarplum-vm-sddm-session.sh check" ;;
    memory-entry) command="bash $stage/sugarplum-vm-memory-entry.sh" ;;
    mach-relay) command="bash $stage/sugarplum-vm-mach-relay.sh" ;;
    drm-smoke) command='bash ~/sugarplum-work/stage/sugarplum-vm-drm-smoke.sh' ;;
    lifecycle|bundles|db|icons|dock-launch)
        export SUGARPLUM_HARNESS_BACKEND=drm
        command="bash $stage/sugarplum-vm-apple-lsd.sh $1" ;;
    suite) command=$suite ;;
    paired|calculator|layout-de|textedit-windows) command="SUGARPLUM_HARNESS_MODE=${1:-paired} $native" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|textedit-windows|finder|finder-folder|finder-browse|menus|menu-perf|dock|lifecycle|bundles|db|icons|dock-launch|suite|drm-smoke|memory-entry|mach-relay|sddm-session|desktop-session|systemuiserver|controlcenter|apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-lifecycle|apple-bundles|apple-db|apple-icons|apple-suite]" >&2; exit 2 ;;
esac
if [[ -n $vm_override ]]; then
    case ${1:-paired} in
        sddm-session | desktop-session | systemuiserver | controlcenter)
            die "$1 cannot test SUGARPLUM_HARNESS_WINDOWSERVER_BIN: SDDM starts the compositor in ~/sugarplum-work/bin" ;;
    esac
    command="export SUGARPLUM_HARNESS_WINDOWSERVER_BIN=\$HOME/$vm_override_dest; $command"
fi
vm_make_current
command="export SUGARPLUM_HARNESS_MANIFEST=$VM_MANIFEST; $command"
# Forward the harness variables (SUGARPLUM_HARNESS_BACKEND=drm just vm-test calculator) to the whole remote command line.
# shellcheck source=vm-forward.sh
. "$here/vm-forward.sh"
command=$(vm_forward_env "$command")
status=0
if [[ $(uname -s) != Darwin ]]; then
    "$here/vm-ssh.sh" "$command" || status=$?
    vm_say_not_current
    exit "$status"
fi
# Redirect stdin away from the tested programs. SSH closing the pipe ends the sampler.
while :; do
    state=$("$here/host-thermal.sh" --level) || state=unknown
    printf '%s\n' "$state" || break
    sleep 3
done | "$here/vm-ssh.sh" "exec 3<&0 </dev/null; export SUGARPLUM_HARNESS_THERMAL_STREAM=1; $command" || status=$?
vm_say_not_current
exit "$status"
