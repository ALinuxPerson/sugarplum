#!/usr/bin/env bash
# Offline checks of sugarplum-vm-backend.sh with stub spectacle, gdbus and compositor commands.
# shellcheck disable=SC2016  # snippets are evaluated by the inner shell
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir "$tmp/bin" "$tmp/logs"
stage=$here
logs=$tmp/logs
export stage logs SUDO_ASKPASS=/bin/true
fail() { echo "FAIL: $*" >&2; exit 1; }

cat > "$tmp/bin/spectacle" <<'STUB'
#!/bin/sh
out=
while [ $# -gt 0 ]; do [ "$1" = -o ] && out=$2; shift; done
echo spectacle > "$out"
STUB
cat > "$tmp/bin/gdbus" <<'STUB'
#!/bin/sh
echo "gdbus $*"
STUB
cat > "$tmp/bin/shot" <<'STUB'
#!/bin/sh
# Called as: shot screenshot socket name --timeout N
echo "$@" > "$STUB_ARGS"
[ -z "${STUB_FAIL:-}" ] || exit 1
[ -n "${STUB_EMPTY:-}" ] || echo png > "$logs/$3"
STUB
cat > "$tmp/bin/compositor" <<'STUB'
#!/bin/sh
echo "pid=$$ env=${MARK:-} args=$*" > "$STUB_OUT"
STUB
chmod +x "$tmp/bin/"*
export PATH=$tmp/bin:$PATH STUB_ARGS=$tmp/args STUB_OUT=$tmp/out

run() { # run BACKEND SNIPPET: source the helper in a fresh shell
    local backend=$1 snippet=$2
    SUGARPLUM_HARNESS_BACKEND=$backend SUGARPLUM_HARNESS_WINDOWSERVER_BIN=$tmp/bin/shot bash -c "set -Eeuo pipefail; source '$here/sugarplum-vm-backend.sh'; $snippet"
}

# Unknown backend is rejected, default is winit.
if SUGARPLUM_HARNESS_BACKEND=x11 bash -c "source '$here/sugarplum-vm-backend.sh'" 2>"$tmp/err"; then fail "x11 accepted"; fi
grep -q 'SUGARPLUM_HARNESS_BACKEND must be winit or drm' "$tmp/err" || fail "no rejection message"
[[ $(env -u SUGARPLUM_HARNESS_BACKEND bash -c "source '$here/sugarplum-vm-backend.sh'; aqua_backend") == winit ]] || fail "default"
echo "ok backend selection"

# Started patterns.
[[ $(run winit aqua_backend_started_pattern) == 'Smithay nested Wayland compositor started' ]] || fail "winit pattern"
[[ $(run drm aqua_backend_started_pattern) == 'Smithay DRM compositor started' ]] || fail "drm pattern"
echo "ok started patterns"

# Maximize: gdbus on winit, a no-op message on drm.
run winit aqua_backend_maximize | grep -q 'Window Maximize' || fail "winit maximize"
[[ $(run drm aqua_backend_maximize) == 'Window maximize skipped (drm backend)' ]] || fail "drm maximize"
echo "ok maximize"

# Snapshots: Spectacle on winit, the compositor plus mv on drm (RELPATH may contain a slash).
mkdir "$logs/calculator-1"
run winit 'aqua_snap /s calculator-1/slow 5'
[[ $(cat "$logs/calculator-1/slow.png") == spectacle ]] || fail "winit snap"
run drm 'aqua_snap /s.sock calculator-1/slow 6'
[[ $(cat "$logs/calculator-1/slow.png") == png ]] || fail "drm snap"
name=$(awk '{print $3}' "$tmp/args")
[[ $name == snap-*.png ]] || fail "temp name $name"
grep -q -- '--timeout 5' "$tmp/args" || fail "tool timeout: $(cat "$tmp/args")"
[[ ! -e $logs/$name ]] || fail "temporary file left behind"
if STUB_FAIL=1 run drm 'aqua_snap /s.sock x 6'; then fail "failed client reported success"; fi
if STUB_EMPTY=1 run drm 'aqua_snap /s.sock x 6'; then fail "missing file reported success"; fi
echo "ok snapshots"

# The compositor's own desktop: asked of the compositor on either backend, never Spectacle.
for backend in winit drm; do
    rm -f "$tmp/args" "$logs/calculator-1/slow.png"
    run "$backend" 'aqua_desktop_snap /s.sock calculator-1/slow 6'
    [[ $(cat "$logs/calculator-1/slow.png") == png ]] || fail "$backend desktop snap: $(cat "$logs/calculator-1/slow.png")"
    [[ $(cat "$tmp/args") == "screenshot /s.sock snap-"*".png --timeout 5" ]] || fail "$backend desktop snap arguments: $(cat "$tmp/args")"
    [[ -z $(ls "$logs"/snap-*.png 2>/dev/null) ]] || fail "$backend desktop snap left a temporary file"
    if STUB_FAIL=1 run "$backend" 'aqua_desktop_snap /s.sock x 6'; then fail "$backend: a failed desktop snap reported success"; fi
    if STUB_EMPTY=1 run "$backend" 'aqua_desktop_snap /s.sock x 6'; then fail "$backend: a missing desktop snap reported success"; fi
done
echo "ok desktop snapshots"

# Use the same point rectangles for both supported desktop screenshot sizes.
(
    export probe="$here/../../config/cache-allowlists"
    # shellcheck source=harness/tests/sugarplum-vm-menus.sh
    source "$stage/sugarplum-vm-menus.sh"
    timeout() { printf '%s' "$mock_dimensions"; }
    mock_dimensions=1280x800
    [[ $(desktop_scale shot.png) == 1 && $(desktop_crop 1 360x24+0+0) == 360x24+0+0 ]]
    mock_dimensions=2560x1600
    [[ $(desktop_scale shot.png) == 2 && $(desktop_crop 2 230x75+1020+40) == 460x150+2040+80 ]]
    mock_dimensions=3420x2148
    if desktop_scale shot.png 2>/dev/null; then fail "accepted a scanout screenshot"; fi
    if desktop_crop 2 invalid; then fail "accepted invalid crop"; fi
)
echo "ok desktop crops"

# After TextEdit closes, Calculator comes to the front and has nothing to redraw: check_front takes its ordering for a sign
# there, and a new frame of the window elsewhere. The lines before the step do not count.
(
    export probe="$here/../../config/cache-allowlists"
    # shellcheck source=harness/tests/sugarplum-vm-menus.sh
    source "$stage/sugarplum-vm-menus.sh"
    logs=$tmp/front; mkdir "$logs"
    # shellcheck disable=SC2034 # read by check_front
    cas_log=yes
    apple_focus_log() { echo 'Making App: ASN:0x0-0x5005 pid:152 "Calculator" into menu bar owning process'; }
    wait_for_event() { tail -n "+$2" "$logs/wayland.log" | grep -qE "$1"; }
    check_menu_frame() { echo "frame $1"; }
    front() { [[ $(check_front "$@") == *"frame $1" ]]; }
    printf '%s\n' 'window flushed pid=152 wid=117 pos=(1,1)' 'window ordered pid=152 wid=117 place=1' \
        'app activated pid=152 previous=Some(126)' 'window released pid=126 wid=116' > "$logs/wayland.log"
    if front closed 152 117 3 ordered; then fail "took an ordering from before the step"; fi
    echo 'window ordered pid=152 wid=117 place=1' >> "$logs/wayland.log"
    front closed 152 117 3 ordered || fail "refused a window that came to the front"
    if front restored 152 117 3; then fail "took a window that was not redrawn after typing"; fi
    echo 'window flushed pid=152 wid=117 pos=(1,1)' >> "$logs/wayland.log"
    front restored 152 117 3 || fail "refused a window that was redrawn"
)
echo "ok menus front"

# A menu command's result counts from the first picture that shows it. One that never does fails with the last picture's
# hash, or is counted once with SUGARPLUM_HARNESS_PIXEL_REPORT=1.
# shellcheck disable=SC2154 # $pixel_mismatches comes from sugarplum-vm-pixels.sh
(
    export probe="$here/../../config/cache-allowlists"
    # shellcheck source=harness/tests/sugarplum-vm-menus.sh
    source "$stage/sugarplum-vm-menus.sh"
    logs=$tmp/result; mkdir "$logs"
    log=$logs/wayland.log
    : > "$log"
    # A command under way must not pass for one that is done because the last of its regions is right.
    if (check_region() { [[ $2 != 360x24+0+0 ]]; }; check_menu_frame list); then fail "a wrong menu bar passed"; fi
    # Every picture is the next word of $pictures, whose last one stays.
    snapshot() {
        echo "$1" >> "$logs/taken"
        echo "${pictures[0]}" > "$logs/$1.png"
        if ((${#pictures[@]} > 1)); then pictures=("${pictures[@]:1}"); fi
    }
    check_menu_frame() { check_region "$2" 360x24+0+0 "$(echo right | sha256sum | cut -d' ' -f1)"; }
    desktop_scale() { echo 1; }
    timeout() { cat "$3"; }
    sleep() { SECONDS=$((SECONDS + 1)); }
    mouse() { :; }
    wait_for_event() { :; }
    wait_for_popup() { echo 104; }
    menu_apps_alive() { :; }
    act() { # STEP PICTURE...: sets $out to the step's status, how many pictures it took of its result, and the mismatches it counted
        local step=$1 status=0
        shift
        pictures=("$@")
        : > "$logs/taken"
        set +e
        (set -e; "$step" list 7 218,12 249,58; echo "counted=$pixel_mismatches") > "$logs/out" 2>&1
        status=$?
        set -e
        out="status=$status taken=$(grep -cv -- '-open$' "$logs/taken") $(grep -o 'counted=.*' "$logs/out" || true)"
    }
    # menu_action first takes a picture of the open menu.
    act menu_action open right
    [[ $out == 'status=0 taken=1 counted=0' ]] || fail "a result that is there at once: $out $(cat "$logs/out")"
    act menu_action open old partial right later
    [[ $out == 'status=0 taken=3 counted=0' ]] || fail "a result after an unchanged and a partial frame: $out $(cat "$logs/out")"
    act menu_action open old late
    [[ $out == 'status=1 taken='* && $(tail -1 "$logs/out") == *"got $(echo late | sha256sum | cut -d' ' -f1)" ]] \
        || fail "a result that never comes: $out $(cat "$logs/out")"
    # The drag is judged by its own picture, not by the one the click left.
    echo right > "$logs/list.png"
    act menu_drag old right
    [[ $out == 'status=0 taken=2 counted=0' && $(sort -u "$logs/taken") == list-drag ]] || fail "a drag's result: $out $(cat "$logs/out")"
    act menu_drag old
    [[ $out == 'status=1 '* ]] || fail "a drag that chose nothing passed: $(cat "$logs/out")"
    # shellcheck disable=SC2034 # read by check_region
    SUGARPLUM_HARNESS_PIXEL_REPORT=1
    act menu_action open old
    [[ $out == 'status=0 taken='*' counted=1' ]] || fail "a result that never comes, only reported: $out $(cat "$logs/out")"
    act menu_action open old right
    [[ $out == 'status=0 taken=2 counted=0' ]] || fail "a late result was reported: $out $(cat "$logs/out")"
)
echo "ok menus results"

# aqua_backend_exec: $! is the compositor PID, env assignments reach it, drm adds its flags.
run winit 'MARK=hello aqua_backend_exec '"$tmp"'/bin/compositor --socket /s > /dev/null & pid=$!; wait $pid'
grep -q 'env=hello args=--socket /s$' "$tmp/out" || fail "winit exec: $(cat "$tmp/out")"
run winit 'MARK=hello aqua_backend_exec '"$tmp"'/bin/compositor --socket /s > /dev/null & pid=$!; wait $pid; grep -q "pid=$pid " '"$tmp"'/out'  || fail "winit pid"
run drm 'MARK=hi aqua_backend_exec '"$tmp"'/bin/compositor --socket /s > /dev/null & pid=$!; wait $pid; grep -q "pid=$pid " '"$tmp"'/out' || fail "drm pid"
grep -q "env=hi args=--socket /s --backend drm --screenshot-dir $logs\$" "$tmp/out" || fail "drm args: $(cat "$tmp/out")"
echo "ok exec"

# The KDE shortcut block: asked for and lifted over D-Bus. A failed restore says so and leaves the flag for the exit path.
[[ $(run winit 'block_kde_shortcuts true') == *'org.kde.KGlobalAccel.blockGlobalShortcuts true' ]] || fail "shortcut block"
out=$(run winit 'kde_shortcuts_need_restore=1; restore_kde_shortcuts; echo "need=$kde_shortcuts_need_restore"')
[[ $out == *'blockGlobalShortcuts false'*'KDE global shortcuts restored'*'need=0' ]] || fail "shortcut restore: $out"
out=$(run winit 'gdbus() { :; }; timeout() { return 1; }; kde_shortcuts_need_restore=1; restore_kde_shortcuts || echo "failed need=$kde_shortcuts_need_restore"' 2>&1)
[[ $out == *'Failed to restore KDE global shortcuts'*'failed need=1' ]] || fail "failed shortcut restore: $out"
echo "ok KDE shortcuts"

# winit enter and restore are no-ops.
run winit 'aqua_backend_enter /nonexistent; aqua_backend_restore'
echo "backend tests passed"
