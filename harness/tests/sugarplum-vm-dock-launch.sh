#!/usr/bin/env bash
# Checkpoint 86 Part 2A Dock click-to-launch probe and reactivation/focus integration helper.
# Sourced by sugarplum-vm-dock.sh for --apple-lsd dock-launch.
# Caller sets work, stage, logs, sock, probe, dsmos_key, DPREFIX, app, app_pids, ws, images.
# In run_dock_launch Dock, Finder and Calculator, which RunningBoard starts with the environment sugarplum-vm-dock-setup.sh
# wrote, are on Apple's own SkyLight. For them the caller also has the Mach relay running and sugarplum-vm-apple-skylight.sh
# sourced, and reads finder_host_pid (Finder's host process), apps (Dock and the ones started) and windows_up (1 once Finder,
# the last to start, has a drawn window).
# sugarplum-vm-desktop-test.sh sources this file for the other functions, which need none of that.
# shellcheck disable=SC2154,SC2034

# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"
# shellcheck source=harness/sugarplum-vm-input.sh
source "$stage/sugarplum-vm-input.sh"

list_front() {
    local out=$1
    timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/apple-lsd/apple-lsd-list" front \
        </dev/null > "$out" 2> "$out.stderr"
}

lsd_app_count() {
    awk -v id="$1" '$1 == "APP" && $2 == id { c++ } END { print c + 0 }' "$2"
}

lsd_app_field() {
    awk -v id="$1" -v col="$2" '$1 == "APP" && $2 == id { print $col; exit }' "$3"
}

lsd_front_asn() {
    awk '$1 == "FRONT" { print $2; exit }' "$1"
}

ws_active_pid() {
    sed -nE 's/.*app activated pid=([0-9]+).*/\1/p' "$logs/wayland.log" | tail -1
}

find_calc_tile() {
    local png=$1
    python3 -I - "$png" <<'PY'
import struct, subprocess, sys

png = sys.argv[1]
with open(png, "rb") as f:
    sig = f.read(24)
assert len(sig) == 24 and sig[:8] == b"\x89PNG\r\n\x1a\n" and sig[12:16] == b"IHDR", png
w, h = struct.unpack(">II", sig[16:24])
crop_y = 700 * h // 800
crop_h = h - crop_y
raw = subprocess.check_output(
    ["convert", png, "-crop", f"{w}x{crop_h}+0+{crop_y}", "+repage", "-depth", "8", "rgb:-"]
)
assert len(raw) == w * crop_h * 3, (len(raw), w, crop_h)
xs = ys = count = 0
for idx in range(0, len(raw), 3):
    r, g, b = raw[idx], raw[idx + 1], raw[idx + 2]
    if r > 200 and 100 < g < 185 and b < 60:
        px = idx // 3
        xs += px % w
        ys += crop_y + px // w
        count += 1
if count < 20:
    sys.exit(1)
print(f"{count} {(xs * 1280) // (count * w)} {(ys * 800) // (count * h)}")
PY
}

pick_finder_click() {
    local finder_pid=$1 first_line=$2
    python3 -I - "$logs/wayland.log" "$finder_pid" "$first_line" <<'PY'
import re, sys

log_path, target_pid, first_line = sys.argv[1], sys.argv[2], int(sys.argv[3])
pat = re.compile(
    r"window flushed pid=(\d+) wid=(\d+) pos=\((-?\d+),(-?\d+)\) size=(\d+)x(\d+) "
)
preferred = None
fallback = None
with open(log_path, "r", encoding="utf-8", errors="replace") as f:
    for idx, line in enumerate(f, 1):
        if idx < first_line:
            continue
        m = pat.search(line)
        if not m or m.group(1) != target_pid:
            continue
        wid, fx, fy, fw, fh = (int(m.group(i)) for i in range(2, 7))
        if fh <= 40:
            continue
        entry = (wid, fx, fy, fw, fh)
        if (fw, fh) != (1280, 800):
            preferred = entry
        else:
            fallback = entry

chosen = preferred or fallback
if chosen is None:
    sys.exit(1)
wid, fx, fy, fw, fh = chosen
if (fw, fh) == (1280, 800):
    cx, cy = 900, 300
else:
    cx = max(fx + 10, min(fx + 120, fx + fw - 10))
    cy = max(fy + 10, min(fy + 80, min(fy + fh - 10, 680)))
print(f"{wid} {fx} {fy} {fw} {fh} {cx} {cy}")
PY
}

# Frame rate run: hover across the magnified Dock and summarize only what was logged meanwhile.
run_dock_sweep() {
    local seconds=10 wayland_before readback_before
    sleep 5
    aqua_snap "$sock" sweep-before 10
    local sampler= host_pid
    if [[ $SUGARPLUM_HARNESS_DOCK_SWEEP == perf ]]; then
        # Needs linux-perf. Resolve the addresses on the Mac with `ipsw dyld a2s`.
        host_pid=$(ps -eo pid=,comm=,args= | awk -v exe="$exe" '$2=="mldr" && $3==exe {print $1}')
        sudo -A cat "/proc/$host_pid/maps" > "$logs/perf-maps.log"
        sudo -A perf record -e cpu-clock -F 499 -g -p "$host_pid" -o "$logs/perf.data" -- sleep "$((seconds + 3))" \
            > "$logs/perf-record.log" 2>&1 &
        sampler=$!
    fi
    # Dock sometimes ignores a hover run entirely (no layer changes), so retry up to three times and say so.
    local attempt
    for attempt in 1 2 3; do
        wayland_before=$(wc -l < "$logs/wayland.log")
        readback_before=$(wc -l < "$logs/layer-readback.log")
        aqua_input 40 sweep --seconds "$seconds" "$logs/wayland.log" 520,775 760,775
        tail -n "+$((wayland_before + 1))" "$logs/wayland.log" > "$logs/sweep-wayland.log"
        tail -n "+$((readback_before + 1))" "$logs/layer-readback.log" > "$logs/sweep-readback.log"
        if grep -q 'window flushed' "$logs/sweep-wayland.log"; then break; fi
        echo "SWEEP_NO_FRAMES attempt=$attempt"
    done
    echo "SWEEP_ATTEMPTS=$attempt"
    if [[ -n $sampler ]]; then
        wait "$sampler" || true
        sudo -A perf script -i "$logs/perf.data" -F comm,ip,dso > "$logs/perf-script.txt" 2>> "$logs/perf-record.log"
        sudo -A chown "$(id -u)" "$logs/perf.data" "$logs/perf-script.txt"
    fi
    aqua_snap "$sock" sweep-after 10
    # The sweep slice also holds the helper's calibration moves, about a second of extra frames.
    python3 -I "$stage/sugarplum-vm-perf.py" "$seconds" "$logs/sweep-wayland.log" "$logs/sweep-readback.log" \
        | tee "$logs/perf.log"
}

# Window list helpers for the visibility and minimize checks (the same as the textedit-windows mode of the native runner):
# fetch_windows writes the compositor's list to $logs/windows-N.json, wstate asks sugarplum-vm-window-state.py about
# Calculator's windows (calc_pid) in the latest one.
wl_count=0
wl_file=
fetch_windows() {
    wl_count=$((wl_count + 1))
    wl_file=$logs/windows-$wl_count.json
    "${SUGARPLUM_HARNESS_WINDOWSERVER_BIN:-$work/bin/sugarplum-windowserver}" \
        window-list "$sock" "windows-$wl_count.json" --timeout 8 > /dev/null && [[ -s $wl_file ]]
}
wstate() {
    python3 -I "$stage/sugarplum-vm-window-state.py" "$@" --pid "$calc_pid" "$wl_file"
}
# poll_windows SECONDS COMMAND...: fresh window lists until COMMAND succeeds, within SECONDS.
poll_windows() {
    local end=$((SECONDS + $1))
    shift
    while :; do
        if fetch_windows && "$@"; then return 0; fi
        ((SECONDS < end)) || return 1
        sleep .5
    done
}
calc_window_on_screen() { wstate present --wid "$calc_wid"; }
calc_window_gone() { ! wstate present --wid "$calc_wid"; }

# Calculator (calc_pid) must have a window on screen that no app window in front of it hides, whichever app is in front.
check_calc_visible() {
    local line wid cover status=0
    fetch_windows || { echo 'FAIL the window list is unavailable, so Calculator may be hidden' >&2; return 1; }
    line=$(wstate windows | head -n 1) || true
    if [[ -z $line ]]; then
        echo "FAIL Calculator (pid $calc_pid) has no window on screen while Finder is in front, see $wl_file" >&2
        return 1
    fi
    read -r wid _ <<< "$line"
    cover=$(wstate covered --wid "$wid") || status=$?
    case $status in
        0) echo "FAIL window $cover hides Calculator's window $wid while Finder is in front, see $wl_file" >&2; return 1 ;;
        1) echo "PASS Calculator's window $wid is visible while Finder is in front" ;;
        *) echo "FAIL cannot tell whether Calculator's window $wid is visible, see $wl_file" >&2; return 1 ;;
    esac
}

# Cmd+M with Calculator active takes its window off screen (AppKit asks the Dock, CoreDockMinimizeItems), and a click on
# Calculator's Dock tile brings it back. Prints PASS or FAIL per step; both are reported if only the restore fails.
check_minimize() {
    local tile_x=$1 tile_y=$2 minimized=0 restored=0 line
    fetch_windows || { echo 'FAIL Calculator window list is unavailable'; return 1; }
    line=$(wstate windows | head -n 1) || true
    if [[ -z $line ]]; then
        echo 'FAIL Calculator has no window on screen before Cmd+M'
        return 1
    fi
    read -r calc_wid _ <<< "$line"
    aqua_input 10 keys 125 50 -50 -125
    if poll_windows 20 calc_window_gone; then
        echo "PASS Cmd+M takes Calculator's window $calc_wid off screen"
        minimized=1
    else
        echo "FAIL Cmd+M left Calculator's window $calc_wid on screen"
    fi
    aqua_snap "$sock" minimized 10 || true
    kill -0 "$app" 2>/dev/null || { echo 'FAIL Dock died after Cmd+M'; return 1; }
    if [[ -n $calc_host_pid ]] && ! kill -0 "$calc_host_pid" 2>/dev/null; then
        echo 'FAIL Calculator exited after Cmd+M'
        return 1
    fi
    echo 'PASS Calculator is still running after Cmd+M'
    aqua_input 18 mouse "$logs/wayland.log" "$tile_x,$tile_y"
    if poll_windows 25 calc_window_on_screen; then
        echo "PASS a click on Calculator's Dock tile brings window $calc_wid back"
        restored=1
    else
        echo "FAIL a click on Calculator's Dock tile did not bring window $calc_wid back"
    fi
    aqua_snap "$sock" restored 10 || true
    ((minimized && restored))
}

run_dock_launch() {
    local dock_pid= dock_wid= deadline tile tile_count tile_x tile_y i
    local launched=0 calc_first_line attempt_dir calc_host_pid= owner
    local calc_pid calc_asn finder_test finder_dir finder_images finder_first_line
    local finder_pid= finder_asn= non_desktop_deadline click_info wid fx fy fw fh cx cy
    local react_tile react_count react_x react_y react_ws_line

    deadline=$((SECONDS + 90))
    while ((SECONDS < deadline)); do
        sample_host
        kill -0 "$app" 2>/dev/null || { echo 'Dock died before level=20 flush' >&2; return 1; }
        # The Dock window is the first window of the Dock process that has level 20 and a flush. Its number
        # varies: the desktop picture window (level INT32_MIN+24) and a level-20 window that is never flushed
        # come first.
        dock_pid=$(sed -nE 's/.*window level set pid=([0-9]+) wid=[0-9]+ level=20( .*)?$/\1/p' "$logs/wayland.log" | tail -1)
        if [[ -n $dock_pid ]]; then
            while read -r wid; do
                if grep -Eq "window flushed pid=$dock_pid wid=$wid " "$logs/wayland.log"; then
                    dock_wid=$wid
                    break
                fi
            done < <(sed -nE "s/.*window level set pid=$dock_pid wid=([0-9]+) level=20( .*)?\$/\\1/p" "$logs/wayland.log")
        fi
        if [[ -n $dock_pid && -n $dock_wid ]]; then
            break
        fi
        dock_pid=
        dock_wid=
        sleep .5
    done
    if [[ -z $dock_pid ]]; then
        echo 'Timed out waiting for a Dock window: window level set pid=... wid=... level=20 + window flushed for the same wid' >&2
        return 1
    fi
    grep -Eq "window level set pid=$dock_pid wid=$dock_wid level=20" "$logs/wayland.log"
    echo "DOCK_READY pid=$dock_pid wid=$dock_wid"
    sleep 1
    apple_skylight_window_list "$sock" dock-ready || true
    if [[ -n ${SUGARPLUM_HARNESS_DOCK_SWEEP:-} ]]; then
        windows_up=1
        run_dock_sweep
        return
    fi

    tile=
    for ((i = 0; i < 6; i++)); do
        sample_host
        kill -0 "$app" 2>/dev/null || { echo 'Dock died before persistent snap' >&2; return 1; }
        aqua_snap "$sock" persistent 10
        if tile=$(find_calc_tile "$logs/persistent.png"); then
            break
        fi
        sleep 2
    done
    if [[ -z $tile ]]; then
        echo 'Failed to locate persistent Calculator Dock tile (>=20 orange pixels)' >&2
        return 1
    fi
    read -r tile_count tile_x tile_y <<< "$tile"
    echo "DOCK_CALC_TILE phase=persistent count=$tile_count x=$tile_x y=$tile_y"
    list_front "$logs/baseline.list" || true
    test -s "$logs/baseline.list"

    # Phase A: Click Calculator's persistent Dock tile and verify launch via RunningBoard.
    apps=(calculator "${apps[@]}")
    aqua_input 18 mouse "$logs/wayland.log" "$tile_x,$tile_y"
    deadline=$((SECONDS + 45))
    while ((SECONDS < deadline)); do
        sample_host
        kill -0 "$app" 2>/dev/null || { echo 'Dock died after persistent tile click' >&2; return 1; }
        list_front "$logs/launch-click.list" || true
        if [[ $(lsd_app_count com.apple.calculator "$logs/launch-click.list") == 1 ]] \
            && grep -Eq 'window flushed.*size=232x321' "$logs/wayland.log"; then
            launched=1
            break
        fi
        sleep .5
    done
    echo "LAUNCH_CLICK launched=$launched"
    if (( ! launched )); then
        echo 'Failed to launch Calculator by clicking its persistent Dock tile' >&2
        aqua_snap "$sock" after-launch-click 10 || true
        return 1
    fi
    sleep 1
    aqua_snap "$sock" after-launch-click 10
    aqua_snap "$sock" calc-running 10
    list_front "$logs/calc-running.list"

    if [[ $(lsd_app_count com.apple.calculator "$logs/calc-running.list") != 1 ]]; then
        echo 'Expected exactly 1 com.apple.calculator entry in calc-running.list' >&2
        cat "$logs/calc-running.list" >&2
        return 1
    fi
    calc_pid=$(lsd_app_field com.apple.calculator 3 "$logs/calc-running.list")
    calc_asn=$(lsd_app_field com.apple.calculator 4 "$logs/calc-running.list")
    if [[ $(lsd_front_asn "$logs/calc-running.list") != "$calc_asn" ]]; then
        echo "Expected FRONT=$calc_asn after Dock launch, got '$(lsd_front_asn "$logs/calc-running.list")'" >&2
        cat "$logs/calc-running.list" >&2
        return 1
    fi
    if [[ $(ws_active_pid) != "$calc_pid" ]]; then
        echo "Expected compositor active_pid=$calc_pid after Dock launch, got '$(ws_active_pid)'" >&2
        return 1
    fi
    echo "CALC_RUNNING pid=$calc_pid asn=$calc_asn"

    # Phase B: Launch and focus Finder, then reactivate Calculator from its Dock tile and type 2 + 3 =.
    finder_test=$DPREFIX/Users/alp/FinderTest
    mkdir -p "$finder_test/Subfolder"
    [[ -e $finder_test/Alpha.txt ]] || : > "$finder_test/Alpha.txt"
    [[ -e $finder_test/Bravo.txt ]] || : > "$finder_test/Bravo.txt"

    finder_dir=$logs/finder
    mkdir -p "$finder_dir"
    finder_images="$selection:$(paste -sd: "$stage/finder-images.txt"):$apple_skylight"
    trace_setup "$finder_dir/trace"
    finder_first_line=$(($(wc -l < "$logs/wayland.log") + 1))
    timeout -k 3 240 darling shell /usr/bin/env STUB_VERBOSE=1 "SUGARPLUM_LOG=info,${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}" \
        DYLD_PRINT_LIBRARIES=1 "${os_log_env[@]}" "SUGARPLUM_LAYER_READBACK_SOCKET=/Volumes/SystemRoot$sock" \
        "SUGARPLUM_LAYER_READBACK_LOG_FILE=/Volumes/SystemRoot$finder_dir/layer-readback.log" DYLD_SHARED_REGION=private \
        "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$finder_images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib$trace_inserts:/usr/lib/libsugarplum-layer-readback.dylib:/usr/lib/libsugarplum-preference-access.dylib" \
        ${trace_env[@]+"${trace_env[@]}"} \
        "DARLING_DSMOS_KEY=$dsmos_key" \
        /System/Library/CoreServices/Finder.app/Contents/MacOS/Finder \
        -NSWindowHostsLayersInWindowServer NO -QuitMenuItem YES -ApplePersistenceIgnoreState YES /Users/alp/FinderTest \
        </dev/null > "$finder_dir/app.log" 2>&1 &
    finder_host_pid=$!
    app_pids+=("$finder_host_pid")
    apps+=(finder)

    deadline=$((SECONDS + 90))
    while ((SECONDS < deadline)); do
        sample_host
        kill -0 "$app" 2>/dev/null || { echo 'Dock died waiting for Finder' >&2; return 1; }
        kill -0 "$finder_host_pid" 2>/dev/null || { echo 'Finder exited during startup' >&2; return 1; }
        list_front "$logs/finder-started.list" || true
        if [[ $(lsd_app_count com.apple.finder "$logs/finder-started.list") -ge 1 ]]; then
            finder_pid=$(lsd_app_field com.apple.finder 3 "$logs/finder-started.list")
            finder_asn=$(lsd_app_field com.apple.finder 4 "$logs/finder-started.list")
            if pick_finder_click "$finder_pid" "$finder_first_line" >/dev/null 2>&1; then
                break
            fi
        fi
        finder_pid=
        sleep .5
    done
    if [[ -z $finder_pid ]]; then
        echo 'Timed out waiting for a Finder window taller than the menu bar to flush' >&2
        return 1
    fi

    # Prefer a non-1280x800 FinderTest or modal alert window if it flushes shortly after Desktop.
    click_info=$(pick_finder_click "$finder_pid" "$finder_first_line")
    windows_up=1
    read -r wid fx fy fw fh cx cy <<< "$click_info"
    if ((fw == 1280 && fh == 800)); then
        non_desktop_deadline=$((SECONDS + 5))
        while ((SECONDS < non_desktop_deadline)); do
            click_info=$(pick_finder_click "$finder_pid" "$finder_first_line")
            read -r wid fx fy fw fh cx cy <<< "$click_info"
            if ((fw != 1280 || fh != 800)); then
                break
            fi
            sleep .5
        done
    fi

    aqua_input 18 mouse "$logs/wayland.log" "$cx,$cy"
    sleep 1.5
    list_front "$logs/finder-focused.list"
    aqua_snap "$sock" finder-focused 10
    apple_skylight_window_list "$sock" finder-focused || true
    if [[ $(ws_active_pid) != "$finder_pid" ]]; then
        echo "Expected compositor active_pid=$finder_pid after Finder click, got '$(ws_active_pid)'" >&2
        return 1
    fi
    if [[ $(lsd_front_asn "$logs/finder-focused.list") != "$finder_asn" ]]; then
        echo "Expected FRONT=$finder_asn after Finder click, got '$(lsd_front_asn "$logs/finder-focused.list")'" >&2
        cat "$logs/finder-focused.list" >&2
        return 1
    fi
    echo "FINDER_FOCUSED pid=$finder_pid asn=$finder_asn wid=$wid size=${fw}x${fh} click=$cx,$cy"
    check_calc_visible || return 1

    if react_tile=$(find_calc_tile "$logs/finder-focused.png"); then
        read -r react_count react_x react_y <<< "$react_tile"
    else
        react_count=0
        react_x=$tile_x
        react_y=$tile_y
    fi
    echo "DOCK_CALC_TILE phase=reactivate count=$react_count x=$react_x y=$react_y"

    react_ws_line=$(($(wc -l < "$logs/wayland.log") + 1))
    aqua_input 18 mouse "$logs/wayland.log" "$react_x,$react_y"
    sleep 2
    aqua_snap "$sock" reactivated 10
    apple_skylight_window_list "$sock" reactivated || true
    list_front "$logs/reactivated.list"

    if ! tail -n "+$react_ws_line" "$logs/wayland.log" \
        | grep -Eq "activation requested.*target=$calc_pid|app activated pid=$calc_pid"; then
        echo "Missing activation request or app activation for calc_pid=$calc_pid after Dock click" >&2
        return 1
    fi
    if [[ $(ws_active_pid) != "$calc_pid" ]]; then
        echo "Expected compositor active_pid=$calc_pid after Dock click, got '$(ws_active_pid)'" >&2
        return 1
    fi
    if [[ $(lsd_app_count com.apple.calculator "$logs/reactivated.list") != 1 ]]; then
        echo 'Expected single com.apple.calculator entry after Dock reactivation' >&2
        cat "$logs/reactivated.list" >&2
        return 1
    fi
    if [[ $(lsd_app_field com.apple.calculator 3 "$logs/reactivated.list") != "$calc_pid" ]] \
        || [[ $(lsd_app_field com.apple.calculator 4 "$logs/reactivated.list") != "$calc_asn" ]] \
        || [[ $(lsd_front_asn "$logs/reactivated.list") != "$calc_asn" ]]; then
        echo "Expected Calculator pid=$calc_pid asn=$calc_asn FRONT=$calc_asn in reactivated.list" >&2
        cat "$logs/reactivated.list" >&2
        return 1
    fi
    echo "CALC_REACTIVATED pid=$calc_pid asn=$calc_asn"

    # Send '2 + 3 =' directly without clicking Calculator's window.
    aqua_input 10 keys 3 -3 42 13 -13 -42 4 -4 13 -13
    sleep 1
    aqua_snap "$sock" reactivated-5 10

    kill -0 "$app" 2>/dev/null || { echo 'Dock died during reactivation test' >&2; return 1; }
    if [[ -n $calc_host_pid ]]; then
        kill -0 "$calc_host_pid" 2>/dev/null || { echo 'Calculator host exited during reactivation test' >&2; return 1; }
    fi
    list_front "$logs/after-keys.list"
    if [[ $(lsd_app_count com.apple.calculator "$logs/after-keys.list") != 1 ]] \
        || [[ $(lsd_front_asn "$logs/after-keys.list") != "$calc_asn" ]]; then
        echo 'Calculator failed to remain single/front after keyboard input' >&2
        cat "$logs/after-keys.list" >&2
        return 1
    fi
    echo 'Completed Dock launch probe and reactivation/focus sequence'
    if [[ ${SUGARPLUM_HARNESS_DOCK_MINIMIZE:-0} == 1 ]]; then
        check_minimize "$react_x" "$react_y" || return 1
        echo 'Completed Dock minimize and restore check'
    else
        echo 'SKIP Cmd+M minimize check: minimizing does not work under Darling yet (SUGARPLUM_HARNESS_DOCK_MINIMIZE=1 runs it)'
    fi
}
