#!/usr/bin/env bash
# Drive a real SDDM login on the pinned 1280x800 DRM desktop, without rebooting Darling. Dock, Finder, Calculator, TextEdit,
# SystemUIServer and ControlCenter are on Apple's own SkyLight. Saves the window lists aw-<label>.json by which
# sugarplum-vm-sddm-session.sh judges the six: desktop, finder, calculator, textedit-ready, systemuiserver and controlcenter.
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
# Where a window ended up, from the lines of an operations log: sets left, top, width and height. An app may draw a window once
# at (0,0) and then only move it, so every line with a place counts, not just a frame's.
window_frame() { # OPS WID
    local place size line="s/.* window (created|moved|shaped|flushed) pid=[0-9]+ wid=$2 pos=\\((-?[0-9]+),(-?[0-9]+)\\)"
    place=$(sed -nE "$line.*/\\2 \\3/p" "$1" | tail -1)
    size=$(sed -nE "$line size=([0-9]+)x([0-9]+).*/\\4 \\5/p" "$1" | tail -1)
    if [[ -z $place || -z $size ]]; then
        echo "No place and size of window wid=$2 in $1" >&2
        return 1
    fi
    read -r left top <<< "$place"
    read -r width height <<< "$size"
}
# The frame of a ControlCenter panel, which must be right below the menu bar.
panel_frame() { # OPS WID
    window_frame "$1" "$2" || return 1
    if ((top != 24)); then
        echo "Panel wid=$2 ended at ($left,$top), not right below the menu bar (y=24)" >&2
        return 1
    fi
}
# The last window that an app ordered in after a line of the log: sets opened_wid.
opened_window() { # PID FIRST_LINE
    opened_wid=$(tail -n "+$2" "$log" | sed -nE "s/.* window ordered pid=$1 wid=([0-9]+) place=1$/\\1/p" | tail -1)
    if [[ -z $opened_wid ]]; then
        echo "pid=$1 opened no window after line $2" >&2
        return 1
    fi
}
# Wait until a window can be seen: it was drawn and ordered in after a line of the log. Either may come first, and a frame from
# before the window got its place counts, since an app may draw it once and then only move it. The title comes before both.
wait_shown() { # PID WID FIRST_LINE
    wait_for_event "window flushed pid=$1 wid=$2 " "$3" || return 1
    wait_for_event "window ordered pid=$1 wid=$2 place=1$" "$3"
}
# The frame of the menu that an app opened after a line of the log. It must be under X, where the click was.
menu_frame() { # PID FIRST_LINE X
    local opened_wid
    opened_window "$1" "$2" || return 1
    window_frame "$log" "$opened_wid" || return 1
    if ((left > $3 || left + width <= $3)); then
        echo "Menu wid=$opened_wid ended at x=$left width=$width, not under the click at x=$3" >&2
        return 1
    fi
}
# The menu bar item with a title, where the server put it last: sets item_wid, item_x and item_w. Items move whenever another one
# comes or changes its width, so look it up again before each use.
status_item() { # PID TITLE
    local frame
    item_wid=$(sed -nE "s/.*window titled pid=$1 wid=([0-9]+) title=\"$2\"$/\\1/p" "$log" | tail -1)
    frame=$(sed -nE "s/.*status frame pid=$1 wid=${item_wid:-none} x=(-?[0-9]+) width=([0-9]+)$/\\1 \\2/p" "$log" | tail -1)
    if [[ -z $frame ]]; then
        echo "No place of the menu bar item $2 of pid=$1" >&2
        return 1
    fi
    read -r item_x item_w <<< "$frame"
}
# The items must fill the right end of the menu bar without a gap, in this order from its end leftwards.
check_status_row() { # PID:TITLE...
    local right=1280 item
    for item in "$@"; do
        status_item "${item%%:*}" "${item#*:}" || return 1
        if ((item_w <= 0 || item_x + item_w != right)); then
            echo "Menu bar item ${item#*:} is at x=$item_x width=$item_w, but should end at $right" >&2
            return 1
        fi
        right=$item_x
    done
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
    declare -A extra_title=([Eject]=EjectExtra [TimeMachine]=AppleTimeMachineExtra)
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
    launch_readback=1 start_desktop_client SystemUIServer "$images:$apple_skylight" '' -menuExtras "($paths)"
    ui=$!
    # Big Sur can defer loading extras for 20 seconds when CGSMenuBarExists is false.
    wait_for_event 'window titled .*title="(EjectExtra|AppleTimeMachineExtra)"' 1 225
    front finder systemuiserver
    owner=$(lsd_app_field com.apple.systemuiserver 3 "$logs/systemuiserver.list")
    [[ $owner =~ ^[0-9]+$ ]]
    extra_items=()
    for name in "${extras[@]}"; do
        title=${extra_title[$name]}
        extra_items+=("$owner:$title")
        wait_for_event "window titled pid=$owner .*title=\"$title\""
        wid=$(sed -nE "s/.*window titled pid=$owner wid=([0-9]+) title=\"$title\".*/\\1/p" "$log" | tail -1)
        [[ $wid =~ ^[0-9]+$ ]]
        grep -F " /System/Library/CoreServices/Menu Extras/$name.menu/Contents/MacOS/$name" "$logs/SystemUIServer/app.log"
        # The app draws an item before the server gives it its place, and on Apple's SkyLight not again after that. The pixels
        # below say whether it is drawn there.
        wait_for_event "window flushed pid=$owner wid=$wid pos=\([-0-9]+,[-0-9]+\) size=38x24"
        wait_for_event "status frame pid=$owner wid=$wid x=-?[0-9]+ width=38$"
    done
    check_status_row "${extra_items[@]}"
    sleep 1
    snapshot systemuiserver
    apple_skylight_window_list "$sock" systemuiserver || true
    # Test the fixed-width status slots separately from the popup. This
    # works with one or both extras and avoids the ticking clock.
    check_extras() {
        local image=$1 extra
        for extra in "${extras[@]}"; do
            status_item "$owner" "${extra_title[$extra]}"
            case $extra in
                Eject) check_region "$image" "38x24+$item_x+0" \
                    1b0e2e70ed681b6ebeaffa56bb25f9e7bf69af979713827eee4202e8c551e766 \
                    019eff9a9d3a5bc9e772ff3fca382e5467893760434dd7d5c22c8a0913276c5b ;;
                TimeMachine) check_region "$image" "38x24+$item_x+0" \
                    b3861bf2e81d82ef070c371ea01b133963295f655f95d12f28ddafe67251fa0b \
                    a430c7362e3ab56b4a973361b349a2b5e3e97b5749f5cf6973d9897a944027dc ;;
            esac
        done
        # The 1x reference of this region is from before Finder moved to Apple's SkyLight. It has not been recorded again, because
        # the session runs at 2x on our VM.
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
    launch_readback=1 start_desktop_client ControlCenter "$images:$apple_skylight" ''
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
    apple_skylight_window_list "$sock" controlcenter || true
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
    if [[ $2 == controlcenter ]]; then
        for title in Clock BentoBox WiFi; do
            wait_for_event "window titled pid=$cc_pid .*title=\"$title\""
            wid=$(sed -nE "s/.*window titled pid=$cc_pid wid=([0-9]+) title=\"$title\".*/\1/p" "$log" | tail -1)
            wait_for_event "status frame pid=$cc_pid wid=$wid x=-?[0-9]+ width=[0-9]+$"
            status_item "$cc_pid" "$title"
            # As for the extras above, its frames may all be from before it got its place.
            wait_for_event "window flushed pid=$cc_pid wid=$item_wid pos=\([-0-9]+,[-0-9]+\) size=${item_w}x24"
        done
        check_status_row "$cc_pid:Clock" "$cc_pid:BentoBox" "${extra_items[@]}" "$cc_pid:WiFi"
    fi
    for name in "${extras[@]}"; do
        open_snap=${name,,}-menu
        status_item "$owner" "${extra_title[$name]}"
        x=$((item_x + item_w / 2))
        first=$(( $(wc -l < "$log") + 1 ))
        mouse "$x,12"
        wait_for_event "window ordered pid=$owner .*place=1$" "$first"
        opened_window "$owner" "$first"
        wait_shown "$owner" "$opened_wid" "$first"
        sleep 1
        snapshot "$open_snap"
        menu_frame "$owner" "$first" "$x"
        # Without the outer 6 points: the corners are round and transparent, and the desktop icon shows through them where the menu
        # is in controlcenter mode. The 1x references are not recorded, because the session runs at 2x on our VM.
        menu_inside=$((width - 12))x$((height - 12))+$((left + 6))+$((top + 6))
        case $name in
            Eject) check_region "$open_snap" "$menu_inside" unrecorded-eject-1x \
                c95de70f685eee8765221fea32301532b7d0c5774d5e73d87c65da29ce4b1bdd ;;
            TimeMachine) check_region "$open_snap" "$menu_inside" unrecorded-timemachine-1x \
                f1da62d1acb5dd60c0959de2ab251d10fc3e6c6414ea24c85ebbf9eb78282228 ;;
        esac
        front finder "tracking-$name"
        mouse "$x,12"
        sleep 1
        snapshot "dismissed-$name"
        check_extras "dismissed-$name"
        kill -0 "$ui"
        menu_apps_alive
        front finder "after-$name"
    done
    if [[ $2 == systemuiserver ]]; then
        sample_host
        exit 0
    fi
fi
if [[ ${2:-} == controlcenter ]]; then
    for title in BentoBox WiFi; do
        status_item "$cc_pid" "$title"
        lower=${title,,}
        center=$((item_x + item_w / 2))
        first=$(( $(wc -l < "$log") + 1 ))
        mouse "$center,12"
        wait_for_event "window titled pid=$cc_pid .*title=\"Control Center\"" "$first"
        panel=$(tail -n "+$first" "$log" | sed -nE "s/.*window titled pid=$cc_pid wid=([0-9]+) title=\"Control Center\".*/\\1/p" | tail -1)
        [[ $panel =~ ^[0-9]+$ ]]
        wait_shown "$cc_pid" "$panel" "$first"
        sleep 1
        snapshot "cc-$lower-open"
        probe_ops=$logs/cc-$lower-ops.txt
        tail -n "+$first" "$log" | grep -E " pid=$cc_pid( |$)" > "$probe_ops"
        panel_frame "$probe_ops" "$panel"
        (( left <= center && center < left + width ))
        # Both panels have transparent margins around their visible controls, so look at the middle.
        panel_scale=$(desktop_scale "$logs/cc-$lower-open.png")
        panel_crop=$(desktop_crop "$panel_scale" "230x75+$((left + (width - 230) / 2))+40")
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
