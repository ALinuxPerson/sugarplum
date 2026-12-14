#!/usr/bin/env bash
# A4D_HARNESS_BACKEND=drm (and A4D_HARNESS_VT) are forwarded to the VM runners.
# Stream macOS Foundation thermal states to the VM over this test's SSH connection.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
case ${1:-paired} in
    apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-suite|apple-lifecycle|apple-bundles|apple-db|apple-icons)
        set -- "${1#apple-}" ;;
esac
stage="\$HOME/aqua4darling-work/stage"
native="bash $stage/aqua-vm-apple-lsd.sh native-events"
finder="bash $stage/aqua-vm-apple-lsd.sh ${1:-finder}"
dock="bash $stage/aqua-vm-apple-lsd.sh dock"
suite="bash $stage/aqua-vm-startup-suite.sh --apple-lsd"
case ${1:-paired} in
    menus)
        export A4D_HARNESS_BACKEND=drm
        command="A4D_HARNESS_MODE=menus A4D_HARNESS_FINDER_INPUT=1 A4D_HARNESS_CHECK_FREADLINK=1 $finder" ;;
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
        command="${goto}${trace}${browse}A4D_HARNESS_FINDER_INPUT=1 A4D_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    dock)
        export A4D_HARNESS_BACKEND=drm
        command=$dock ;;
    finder) command="A4D_HARNESS_CHECK_FREADLINK=1 $finder" ;;
    systemuiserver)
        menu_extra=${A4D_HARNESS_MENU_EXTRA:-both}
        case $menu_extra in
            both) bundle_names=(Eject TimeMachine) ;;
            eject) bundle_names=(Eject) ;;
            timemachine) bundle_names=(TimeMachine) ;;
            *) echo "Unsupported A4D_HARNESS_MENU_EXTRA: $menu_extra (expected both, eject or timemachine)" >&2; exit 2 ;;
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
            "$root/config/cache-allowlists/systemuiserver-images.txt" vm:aqua4darling-work/stage/ || exit 1
        session="bash $stage/aqua-vm-sddm-session.sh"
        command="$session install && A4D_HARNESS_MENU_EXTRA=$(printf %q "$menu_extra") $session systemuiserver" ;;
    controlcenter)
        root=$(cd "$here/../.." && pwd)
        "$here/vm-scp.sh" -r "$root/media/20G1443/root/System/Library/CoreServices/ControlCenter.app" \
            "$root/config/cache-allowlists/controlcenter-images.txt" \
            "$root/config/cache-allowlists/systemuiserver-images.txt" vm:aqua4darling-work/stage/ || exit 1
        session="bash $stage/aqua-vm-sddm-session.sh"
        command="$session install && $session controlcenter" ;;
    desktop-session)
        session="bash $stage/aqua-vm-sddm-session.sh"
        command="$session install && $session desktop && $session desktop" ;;
    sddm-session) command="bash $stage/aqua-vm-sddm-session.sh install && bash $stage/aqua-vm-sddm-session.sh check" ;;
    drm-smoke) command='bash ~/aqua4darling-work/stage/aqua-vm-drm-smoke.sh' ;;
    lifecycle|bundles|db|icons|dock-launch)
        export A4D_HARNESS_BACKEND=drm
        command="bash $stage/aqua-vm-apple-lsd.sh $1" ;;
    suite) command=$suite ;;
    direct) command="A4D_HARNESS_MODE=paired A4D_SKYLIGHT_EVENT_PATH=direct $native" ;;
    paired|calculator|layout-de) command="A4D_HARNESS_MODE=${1:-paired} $native" ;;
    *) echo "Usage: $0 [paired|calculator|layout-de|direct|finder|finder-folder|finder-browse|menus|dock|lifecycle|bundles|db|icons|dock-launch|suite|drm-smoke|sddm-session|desktop-session|systemuiserver|controlcenter|apple-paired|apple-calculator|apple-finder-browse|apple-menus|apple-dock|apple-lifecycle|apple-bundles|apple-db|apple-icons|apple-suite]" >&2; exit 2 ;;
esac
# Forward the compositor backend selection (A4D_HARNESS_BACKEND=drm just vm-test calculator).
for name in A4D_HARNESS_BACKEND A4D_HARNESS_VT A4D_HARNESS_DOCK_TIMEOUT A4D_HARNESS_MENU_EXTRA; do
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
