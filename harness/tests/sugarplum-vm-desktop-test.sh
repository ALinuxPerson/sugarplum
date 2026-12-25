#!/usr/bin/env bash
# Drive a real SDDM login on the pinned 1280x800 DRM desktop, without rebooting Darling. Dock, Finder, Calculator, TextEdit
# and SystemUIServer are on Apple's own SkyLight, and ControlCenter on our pinned one. Saves the window lists aw-<label>.json by
# which sugarplum-vm-sddm-session.sh judges the five: desktop, finder, calculator, textedit-ready and systemuiserver.
# shellcheck disable=SC2034,SC2154 # shared runner variables
set -Eeuo pipefail
work=$HOME/sugarplum-work
stage=$work/stage
logs=$1
log=$logs/wayland.log
sock=$work/session/windowserver.sock
probe=$stage/dist/experiments/big-sur-cache
export DPREFIX=$work/prefix-apple-desktop SUGARPLUM_HARNESS_BACKEND=drm
source "$stage/sugarplum-vm-backend.sh"
source "$stage/sugarplum-vm-dock-launch.sh"
source "$stage/sugarplum-vm-menus.sh"
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$stage/sugarplum-vm-apple-skylight.sh"
trap 'echo "Desktop failed at line $LINENO"; aqua_snap "$sock" failure 8 || true' ERR
trap pixel_report_exit EXIT
sample_host() {
    local deadline=0
    startup_budget desktop 1
}
keys() { aqua_input 12 keys "$@"; }
mouse() { aqua_input 18 mouse "$log" "$@"; }
snapshot() { aqua_snap "$sock" "$1" 10; }
wait_for_event() {
    local pattern=$1 first=${2:-1} checks=${3:-50} n
    for ((n=0; n<checks; n++)); do
        if tail -n "+$first" "$log" | grep -E "$pattern" >/dev/null; then return; fi
        sleep .2
    done
    echo "Missing event $pattern" >&2
    return 1
}
front() {
    local name=$1 label=$2 pid
    list_front "$logs/$label.list"
    test "$(lsd_app_count "com.apple.$name" "$logs/$label.list")" = 1
    pid=$(lsd_app_field "com.apple.$name" 3 "$logs/$label.list")
    echo "$label pid=$pid active=$(ws_active_pid)"
    test "$pid" = "$(ws_active_pid)"
    test "$(lsd_front_asn "$logs/$label.list")" = "$(lsd_app_field "com.apple.$name" 4 "$logs/$label.list")"
}
quit_front() {
    local id=$1 n
    local rbs=$DPREFIX/var/log/apple-runningboardd.stderr first=1
    if [[ $id == calculator ]]; then first=$(( $(wc -l < "$rbs") + 1 )); fi
    keys 125 16 -16 -125
    for ((n=0; n<20; n++)); do
        sleep .5
        # No application owns the menu bar after the last foreground app quits.
        timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/apple-lsd/apple-lsd-list" \
            </dev/null > "$logs/quit-$id.list" 2> "$logs/quit-$id.list.stderr"
        test "$(lsd_app_count com.apple.dock "$logs/quit-$id.list")" = 1
        if [[ $id == calculator ]]; then
            if tail -n "+$first" "$rbs" | grep -Fx "[aqua-rbs] exited pid=$calc_pid status=0" \
                && [[ $(lsd_app_count com.apple.calculator "$logs/quit-$id.list") == 0 ]]; then
                return
            fi
        elif [[ $(lsd_app_count "com.apple.$id" "$logs/quit-$id.list") == 0 ]]; then
            return
        fi
    done
    ps -C mldr,darling,darlingserver -o pid,ppid,stat,comm > "$logs/quit-processes.txt" || true
    cat "$logs/quit-$id.list"
    return 1
}
sample_host
wait_for_event 'window level set .*level=20' 1 350
# How high up AppKit puts Finder's alert, and later its folder window, depends on whether Dock had said where it is by then.
wait_for_event 'window flushed .*pos=\(510,[0-9]+\) size=260x284' 1 250
app=$(cat "$logs/Finder/host.pid")
app_pids=("$(cat "$logs/Dock/host.pid")")
sleep 1
alert_y=$(sed -nE 's/.*window flushed .*pos=\(510,([0-9]+)\) size=260x284 .*/\1/p' "$log" | tail -1)
alert_ok=640,$((alert_y + 250))
snapshot desktop
apple_skylight_window_list "$sock" desktop || true
if [[ ${2:-} == systemuiserver || ${2:-} == controlcenter ]]; then
    menu_extra=${3:-${SUGARPLUM_HARNESS_MENU_EXTRA:-both}}
    case $menu_extra in
        both) extras=(Eject TimeMachine) ;;
        eject) extras=(Eject) ;;
        timemachine) extras=(TimeMachine) ;;
        *) echo "Unsupported menu extra: $menu_extra" >&2; exit 2 ;;
    esac
    paths=
    for name in "${extras[@]}"; do
        paths+="${paths:+,}\"/System/Library/CoreServices/Menu Extras/$name.menu\""
    done
    mouse "$alert_ok"
    sleep 1
    front finder before-extra
    dsmos_key=$(< "$work/secrets/dsmos-key")
    test "${#dsmos_key}" = 64
    images="$selection:$(cat "$stage"/{finder,dock,systemuiserver}-images.txt | paste -sd: -)"
    # For this launch only: ControlCenter is on our SkyLight.
    launch_readback=1 start_desktop_client SystemUIServer "$images:$apple_skylight" '' -menuExtras "($paths)"
    ui=$!
    # Big Sur can defer loading extras for 20 seconds when CGSMenuBarExists is false.
    wait_for_event 'window titled .*title="(EjectExtra|AppleTimeMachineExtra)"' 1 225
    front finder systemuiserver
    owner=$(lsd_app_field com.apple.systemuiserver 3 "$logs/systemuiserver.list")
    [[ $owner =~ ^[0-9]+$ ]]
    x=1242
    for name in "${extras[@]}"; do
        case $name in
            Eject) title=EjectExtra ;;
            TimeMachine) title=AppleTimeMachineExtra ;;
        esac
        wait_for_event "window titled pid=$owner .*title=\"$title\""
        wid=$(sed -nE "s/.*window titled pid=$owner wid=([0-9]+) title=\"$title\".*/\\1/p" "$log" | tail -1)
        [[ $wid =~ ^[0-9]+$ ]]
        grep -F " /System/Library/CoreServices/Menu Extras/$name.menu/Contents/MacOS/$name" "$logs/SystemUIServer/app.log"
        # The app draws an item before the server gives it its place, and on Apple's SkyLight not again after that. The pixels
        # below say whether it is drawn there.
        wait_for_event "window flushed pid=$owner wid=$wid pos=\([-0-9]+,[-0-9]+\) size=38x24"
        wait_for_event "status frame pid=$owner wid=$wid x=$x width=38$"
        x=$((x - 38))
    done
    sleep 1
    snapshot systemuiserver
    apple_skylight_window_list "$sock" systemuiserver || true
    # Test the fixed-width status slots separately from the popup. This
    # works with one or both extras and avoids the ticking clock.
    check_extras() {
        local image=$1 extra left=1242
        for extra in "${extras[@]}"; do
            case $extra in
                Eject) check_region "$image" "38x24+$left+0" \
                    1b0e2e70ed681b6ebeaffa56bb25f9e7bf69af979713827eee4202e8c551e766 \
                    019eff9a9d3a5bc9e772ff3fca382e5467893760434dd7d5c22c8a0913276c5b ;;
                TimeMachine) check_region "$image" "38x24+$left+0" \
                    b3861bf2e81d82ef070c371ea01b133963295f655f95d12f28ddafe67251fa0b \
                    a430c7362e3ab56b4a973361b349a2b5e3e97b5749f5cf6973d9897a944027dc ;;
            esac
            left=$((left - 38))
        done
        # The 1x references of this region, here and with a menu open, are from before Finder moved to Apple's SkyLight. They have
        # not been recorded again, because the session runs at 2x on our VM.
        check_region "$image" 260x106+1020+24 \
            6d47d1a8ab7d7c4df5a8e4f10078ed8b245c65a2e2bb095169bd1133c4f9f532 \
            4cbc441010487f7ea473ee3c133b5f6413f44505f59c42131528bf68fb585e7d
    }
    check_extras systemuiserver
fi
if [[ ${2:-} == controlcenter ]]; then
    mouse "$alert_ok"
    sleep 1
    front finder before-controlcenter
    dsmos_key=$(< "$work/secrets/dsmos-key")
    test "${#dsmos_key}" = 64
    images="$selection:$(cat "$stage"/{finder,dock,systemuiserver,controlcenter}-images.txt | paste -sd: -)"
    mark=$(wc -l < "$log")
    start_desktop_client ControlCenter "$images" ''
    cc=$!
    cc_pid=
    cc_settle=0
    poll=0
    cc_start=$SECONDS
    while (( SECONDS - cc_start < 90 )); do
        kill -0 "$cc" 2>/dev/null || break
        if (( poll++ % 2 == 0 )); then
            timeout -k 2 10 darling shell "/Volumes/SystemRoot$stage/apple-lsd/apple-lsd-list" \
                </dev/null > "$logs/controlcenter.list" 2>/dev/null || true
            cc_pid=$(lsd_app_field com.apple.controlcenter 3 "$logs/controlcenter.list" || true)
            [[ $cc_pid =~ ^[0-9]+$ ]] || cc_pid=
        fi
        if [[ -n $cc_pid && $cc_settle == 0 ]] \
            && tail -n "+$((mark + 1))" "$log" | grep -E "window flushed pid=$cc_pid " >/dev/null; then
            cc_settle=$((SECONDS + 20)) # 20 s for the menu bar items to settle
        fi
        if (( cc_settle > 0 && SECONDS >= cc_settle )); then break; fi
        sleep .5
    done
    cc_exit=
    if kill -0 "$cc" 2>/dev/null; then
        cc_alive=yes
    else
        cc_alive=no
        wait "$cc" || cc_exit=$?
        cc_exit=${cc_exit:-0}
    fi
    snapshot controlcenter
    ops=$logs/controlcenter-ops.txt
    : > "$ops"
    if [[ -n $cc_pid ]]; then
        { tail -n "+$((mark + 1))" "$log" | grep -E " pid=$cc_pid( |$)" || true; } > "$ops"
    fi
    cc_app_log=$logs/ControlCenter/app.log
    cc_windows=$(grep -E ' window created ' "$ops" | sed -nE 's/.* wid=([0-9]+).*/\1/p' | sort -u | wc -l || true)
    cc_titles=$(sed -nE 's/.*window titled .*title="(.*)"$/\1/p' "$ops" | paste -sd, - || true)
    cc_flush=$(sed -nE 's/.*window flushed .* (pos=\([-0-9]+,[-0-9]+\) size=[0-9]+x[0-9]+).*/\1/p' "$ops" | sort -u | paste -sd' ' - || true)
    cc_image=$(sed -nE 's/.*dyld: Library not loaded: (.*)$/\1/p' "$cc_app_log" 2>/dev/null | head -n 1 || true)
    cc_symbol=$(grep -A3 -m1 'dyld: Symbol not found:' "$cc_app_log" 2>/dev/null | grep -E 'Symbol not found:|Expected in:' | tr '\n' ' ' || true)
    cc_crash=$(grep -m1 -F '[crash_trace] signal=' "$cc_app_log" 2>/dev/null || true)
    {
        echo "CONTROLCENTER_ALIVE=$cc_alive"
        echo "CONTROLCENTER_EXIT=$cc_exit"
        echo "CONTROLCENTER_LSD_PID=$cc_pid"
        echo "CONTROLCENTER_WINDOWS=$cc_windows"
        echo "CONTROLCENTER_TITLES=$cc_titles"
        echo "CONTROLCENTER_FLUSH_POSITIONS=$cc_flush"
        echo "CONTROLCENTER_MISSING_IMAGE=$cc_image"
        echo "CONTROLCENTER_MISSING_SYMBOL=$cc_symbol"
        echo "CONTROLCENTER_CRASH=$cc_crash"
    } | tee "$logs/controlcenter-summary.txt"
    [[ $cc_alive == yes && -n $cc_pid ]]
fi
if [[ ${2:-} == systemuiserver || ${2:-} == controlcenter ]]; then
    x=1260
    for name in "${extras[@]}"; do
        open_snap=${name,,}-menu
        first=$(( $(wc -l < "$log") + 1 ))
        mouse "$x,12"
        wait_for_event "window ordered pid=$owner .*place=1$" "$first"
        sleep 1
        snapshot "$open_snap"
        case $name in
            Eject) check_region "$open_snap" 260x106+1020+24 \
                634cbf3c0b0f891ad046fe5746dcd5b42d4af2a46939569a405d831f23e1a797 \
                156528dcff67b8eddfd3587a5023ab4eb9f267a18ccab260dcc57e318f98a55e ;;
            TimeMachine) check_region "$open_snap" 260x106+1020+24 \
                00ba66ae17033f50a16afbae49cee79f5c5a8ce48da6a13221d00dade9137da5 \
                071fa3461d4b8db87786cc7ffecaa5fb618446599b0d5d4938efc31bc9d80259 ;;
        esac
        front finder "tracking-$name"
        mouse "$x,12"
        sleep 1
        snapshot "dismissed-$name"
        check_extras "dismissed-$name"
        kill -0 "$ui"
        menu_apps_alive
        front finder "after-$name"
        x=$((x - 38))
    done
    if [[ $2 == systemuiserver ]]; then
        sample_host
        exit 0
    fi
fi
if [[ ${2:-} == controlcenter ]]; then
    # The two 38-point extras occupy [1204,1280). Walk left from there.
    right=1204
    for title in Clock BentoBox WiFi; do
        item_wid=$(sed -nE "s/.*window titled pid=$cc_pid wid=([0-9]+) title=\"$title\".*/\1/p" "$log" | tail -1)
        [[ $item_wid =~ ^[0-9]+$ ]]
        read -r item_x item_w < <(sed -nE "s/.*window flushed pid=$cc_pid wid=$item_wid pos=\(([0-9]+),0\) size=([0-9]+)x24 .*/\1 \2/p" "$log" | tail -1)
        (( item_w > 0 && item_x + item_w == right ))
        right=$item_x
        [[ $title != Clock ]] || continue
        lower=${title,,}
        center=$((item_x + item_w / 2))
        first=$(( $(wc -l < "$log") + 1 ))
        mouse "$center,12"
        wait_for_event "window titled pid=$cc_pid .*title=\"Control Center\"" "$first"
        sleep 1
        snapshot "cc-$lower-open"
        probe_ops=$logs/cc-$lower-ops.txt
        tail -n "+$first" "$log" | grep -E " pid=$cc_pid( |$)" > "$probe_ops"
        panel=$(sed -nE 's/.*window titled .*wid=([0-9]+) title="Control Center".*/\1/p' "$probe_ops" | tail -1)
        [[ $panel =~ ^[0-9]+$ ]]
        read -r left width < <(sed -nE "s/.*window flushed .*wid=$panel pos=\(([0-9]+),24\) size=([0-9]+)x[0-9]+ .*/\1 \2/p" "$probe_ops" | tail -1)
        (( left <= center && center < left + width ))
        # Both panels have transparent margins around their visible controls.
        panel_scale=$(desktop_scale "$logs/cc-$lower-open.png")
        panel_crop=$(desktop_crop "$panel_scale" 230x75+1020+40)
        variation=$(timeout 5 convert "$logs/cc-$lower-open.png" -crop "$panel_crop" -format '%[fx:standard_deviation]' info:)
        echo "CC_${title^^}_PANEL=$panel x=$left width=$width variation=$variation" | tee -a "$logs/controlcenter-summary.txt"
        awk -v v="$variation" 'BEGIN { exit !(v > 0.04) }'
        front finder "tracking-$lower"
        mouse "$center,12"
        sleep 1
        snapshot "cc-$lower-dismissed"
        kill -0 "$ui" "$cc"
    done
    kill -0 "${app_pids[0]}"
    front finder after-controlcenter
    sample_host
    exit 0
fi
mouse "$alert_ok"
sleep 1
keys 125 42 34 -34 -42 -125
wait_for_event 'window titled .*title="Go to Folder"'
sleep 1
# shellcheck disable=SC2046
keys 125 30 -30 -125 $(path_keys /Users/alp/FinderTest)
keys 28 -28
wait_for_event 'window titled .*title="FinderTest"'
sleep 2
mouse 950,350
keys 125 2 -2 -125 # Icons, including after an interrupted List test
keys 48 -48
sleep 1
folder_y=$(sed -nE 's/.*window flushed .*pos=\(180,([0-9]+)\) size=920x436 .*/\1/p' "$log" | tail -1)
[[ $folder_y =~ ^[0-9]+$ ]]
snapshot finder
apple_skylight_window_list "$sock" finder || true
front finder finder
test "$(lsd_app_count com.apple.dock "$logs/finder.list")" = 1
test "$(lsd_app_count com.apple.calculator "$logs/finder.list")" = 0
test "$(lsd_app_count com.apple.TextEdit "$logs/finder.list")" = 0
finder_pid=$(ws_active_pid)
check_menu_frame finder
menu_action list "$finder_pid" 218,12 249,58
menu_action icons "$finder_pid" 218,12 249,36
sample_host
tile=$(find_calc_tile "$logs/icons.png")
read -r _ tx ty <<< "$tile"
aqua_input 18 mouse --hover "$log" "$tx,$ty"
wait_for_event 'window flushed .*size=232x321' 1 225
sleep 1
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep 1
snapshot calculator
apple_skylight_window_list "$sock" calculator || true
front calculator calculator
calc_pid=$(ws_active_pid)
read -r x y < <(sed -nE "s/.*window flushed pid=$calc_pid .*pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$log" | tail -1)
display_region="52x42+$((x+175))+$((y+30))"
check_menu_frame calculator
menu_action scientific "$calc_pid" 245,12 266,59
menu_action basic "$calc_pid" 245,12 260,36
SUGARPLUM_HARNESS_APP_LOG=${SUGARPLUM_HARNESS_APP_LOG:-sugarplum_layer_readback=debug}
launch_readback=1
# TextEdit first draws its document window at 586x476 and then makes it 601x491.
menu_launch textedit /System/Applications/TextEdit.app/Contents/MacOS/TextEdit "$selection:$apple_skylight" 'window flushed.*pos=\(118,54\).*601x491'
sleep 1
mouse 145,185
keys 30 -30 16 -16 22 -22 30 -30
sleep 1
snapshot textedit
front TextEdit textedit
check_menu_frame textedit
menu_action undone "$(ws_active_pid)" 180,12 216,36
tile=$(find_calc_tile "$logs/undone.png")
read -r _ tx ty <<< "$tile"
aqua_input 18 mouse --hover "$log" "$tx,$ty"
sleep 2
front calculator reactivated
test "$(ws_active_pid)" = "$calc_pid"
keys 7 -7
sleep 1
snapshot calculator-return
check_menu_frame calculator-return
quit_front calculator
sleep 1.5
snapshot after-quit
relaunch_line=$(( $(wc -l < "$log") + 1 ))
tile=$(find_calc_tile "$logs/after-quit.png")
read -r _ tx ty <<< "$tile"
aqua_input 18 mouse --hover "$log" "$tx,$ty"
wait_for_event 'window flushed .*size=232x321' "$relaunch_line" 225
sleep 1
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep 1
snapshot calculator-relaunch
front calculator relaunched
relaunch_pid=$(ws_active_pid)
test "$relaunch_pid" != "$calc_pid"
read -r x y < <(sed -nE "s/.*window flushed pid=$relaunch_pid .*pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$log" | tail -1)
display_region="52x42+$((x+175))+$((y+30))"
check_menu_frame calculator-relaunch
calc_pid=$relaunch_pid
quit_front calculator
mouse 145,185
sleep 1
front TextEdit returned
quit_front TextEdit
mouse 950,350
sleep 1
front finder final
quit_front finder
kill -0 "${app_pids[0]}"
sample_host
