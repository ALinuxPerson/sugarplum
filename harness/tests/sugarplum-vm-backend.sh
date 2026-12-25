#!/usr/bin/env bash
# Sourced by the VM runners to pick the compositor backend with SUGARPLUM_HARNESS_BACKEND (winit, the default, or drm).
# Requires $stage, $logs and SUDO_ASKPASS from the runner. On drm it sources sugarplum-vm-vt.sh (VT safety) and the
# compositor runs on a spare VT (SUGARPLUM_HARNESS_VT, default 8) with seatd; screenshots then come from the compositor
# instead of Spectacle, and KDE window maximizing is skipped.
#   aqua_backend                      the validated backend name
#   aqua_backend_started_pattern      log line that says the compositor is up
#   aqua_backend_enter PIDFILE        drm: switch to the spare VT (starts the watchdog); winit: nothing
#   aqua_backend_exec BIN ARGS...     run the compositor; use as `ENV=... aqua_backend_exec ... > log 2>&1 &`,
#                                     the function execs inside the background subshell so $! is the compositor PID
#   aqua_backend_restore              drm: aqua_vt_restore (stop the compositor, back to KDE's VT); winit: nothing
#   aqua_backend_maximize             winit: KDE Window Maximize; drm: skipped
#   aqua_snap SOCKET RELPATH [LIMIT]  write $logs/RELPATH.png (winit: Spectacle, which has the host window's title bar and
#                                     scaling, default limit 10 s; drm: aqua_desktop_snap)
#   aqua_desktop_snap SOCKET RELPATH [LIMIT]
#                                     the same file on either backend, but always the compositor's own desktop (1280x800
#                                     points without the cursor), for pixel checks: through sugarplum-vm-screenshot.py, moved
#                                     from a flat temporary name. The compositor writes it next to its log file, so on winit
#                                     SUGARPLUM_WINDOWSERVER_LOG_FILE must be in $logs
#   block_kde_shortcuts true|false    winit: stop KDE from taking its global shortcuts (Meta+T, Meta+Q and so on) before our
#                                     window gets the keys, or let it again. Set kde_shortcuts_need_restore=1 before `true`
#   restore_kde_shortcuts             the same as `false`, and clears kde_shortcuts_need_restore. The runner calls it on every
#                                     exit path while that is 1: a block outlives the run
# shellcheck disable=SC2154  # $stage and $logs come from the sourcing runner

case ${SUGARPLUM_HARNESS_BACKEND:-winit} in
    winit | drm) ;;
    *)
        echo "SUGARPLUM_HARNESS_BACKEND must be winit or drm (got '${SUGARPLUM_HARNESS_BACKEND}')" >&2
        return 2
        ;;
esac

# The interpreter for the screenshot client. Tests override it.
aqua_backend_python=${aqua_backend_python:-/usr/bin/python3}
aqua_snap_count=0

aqua_backend() {
    printf '%s' "${SUGARPLUM_HARNESS_BACKEND:-winit}"
}

if [[ $(aqua_backend) == drm ]]; then
    # shellcheck source=harness/sugarplum-vm-vt.sh
    source "$stage/sugarplum-vm-vt.sh"
fi

aqua_backend_started_pattern() {
    if [[ $(aqua_backend) == drm ]]; then
        printf '%s' 'Smithay DRM compositor started'
    else
        printf '%s' 'Smithay nested Wayland compositor started'
    fi
}

aqua_backend_enter() {
    [[ $(aqua_backend) == drm ]] || return 0
    aqua_vt_enter "${SUGARPLUM_HARNESS_VT:-8}" "$1" || { echo "could not enter VT ${SUGARPLUM_HARNESS_VT:-8}" >&2; return 1; }
}

aqua_backend_exec() {
    if [[ $(aqua_backend) == drm ]]; then
        local bin=$1
        shift
        exec env -u DISPLAY -u WAYLAND_DISPLAY LIBSEAT_BACKEND=seatd "$bin" "$@" \
            --backend drm --screenshot-dir "$logs"
    fi
    exec "$@"
}

aqua_backend_restore() {
    [[ $(aqua_backend) == drm ]] || return 0
    aqua_vt_restore
}

aqua_backend_maximize() {
    if [[ $(aqua_backend) == drm ]]; then
        echo 'Window maximize skipped (drm backend)'
        return 0
    fi
    gdbus call --session --dest org.kde.kglobalaccel --object-path /component/kwin --method org.kde.kglobalaccel.Component.invokeShortcut 'Window Maximize'
}

block_kde_shortcuts() {
    timeout -k 1 3 gdbus call --session --dest org.kde.kglobalaccel \
        --object-path /kglobalaccel --method org.kde.KGlobalAccel.blockGlobalShortcuts "$1"
}

restore_kde_shortcuts() {
    if ! block_kde_shortcuts false; then
        echo 'Failed to restore KDE global shortcuts' >&2
        return 1
    fi
    kde_shortcuts_need_restore=0
    echo 'KDE global shortcuts restored'
}

aqua_snap() {
    if [[ $(aqua_backend) == drm ]]; then
        aqua_desktop_snap "$@"
        return
    fi
    timeout -k 2 "${3:-10}" spectacle -a -b -n -o "$logs/$2.png"
}

aqua_desktop_snap() {
    local sock=$1 rel=$2 limit=${3:-10} name
    aqua_snap_count=$((aqua_snap_count + 1))
    name=snap-$$-$aqua_snap_count.png
    timeout -k 2 "$limit" "$aqua_backend_python" -I "$stage/sugarplum-vm-screenshot.py" "$sock" "$name" \
        --timeout "$((limit - 1))" || { rm -f "$logs/$name"; return 1; }
    [[ -s $logs/$name ]] || return 1
    mv -f "$logs/$name" "$logs/$rel.png"
}
