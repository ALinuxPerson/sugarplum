#!/usr/bin/env bash
# Drive a real SDDM login on the pinned 1280x800 DRM desktop, without rebooting Darling.
# shellcheck disable=SC2034,SC2154 # shared runner variables
set -Eeuo pipefail
work=$HOME/aqua4darling-work
stage=$work/stage
logs=$1
log=$logs/wayland.log
sock=$work/session/windowserver.sock
probe=$stage/dist/experiments/big-sur-cache
export DPREFIX=$work/prefix-apple-desktop A4D_HARNESS_BACKEND=drm
source "$stage/aqua-vm-backend.sh"
source "$stage/aqua-vm-dock-launch.sh"
source "$stage/aqua-vm-menus.sh"
trap 'echo "Desktop failed at line $LINENO"; aqua_snap "$sock" failure 8 || true' ERR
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
wait_for_event 'OP_LEVEL .*level=20' 1 350
wait_for_event 'OP_FLUSH .*pos=\(510,148\) size=260x284' 1 250
app=$(cat "$logs/Finder/host.pid")
app_pids=("$(cat "$logs/Dock/host.pid")")
sleep 1
snapshot desktop
if [[ ${2:-} == systemuiserver ]]; then
    menu_extra=${3:-${A4D_HARNESS_MENU_EXTRA:-both}}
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
    mouse 640,398
    sleep 1
    front finder before-extra
    dsmos_key=$(< "$work/secrets/dsmos-key")
    test "${#dsmos_key}" = 64
    images="$selection:$(cat "$stage"/{finder,dock,systemuiserver}-images.txt | paste -sd: -)"
    start_desktop_client SystemUIServer "$images" '' -menuExtras "($paths)"
    ui=$!
    # Big Sur can defer loading extras for 20 seconds when CGSMenuBarExists is false.
    wait_for_event 'OP_TITLE .*title="(EjectExtra|AppleTimeMachineExtra)"' 1 225
    front finder systemuiserver
    owner=$(lsd_app_field com.apple.systemuiserver 3 "$logs/systemuiserver.list")
    [[ $owner =~ ^[0-9]+$ ]]
    x=1242
    for name in "${extras[@]}"; do
        case $name in
            Eject) title=EjectExtra ;;
            TimeMachine) title=AppleTimeMachineExtra ;;
        esac
        wait_for_event "OP_TITLE pid=$owner .*title=\"$title\""
        wid=$(sed -nE "s/.*OP_TITLE pid=$owner wid=([0-9]+) title=\"$title\".*/\\1/p" "$log" | tail -1)
        [[ $wid =~ ^[0-9]+$ ]]
        grep -F " /System/Library/CoreServices/Menu Extras/$name.menu/Contents/MacOS/$name" "$logs/SystemUIServer/app.log"
        wait_for_event "OP_FLUSH pid=$owner wid=$wid pos=\($x,0\) size=38x24"
        x=$((x - 38))
    done
    sleep 1
    snapshot systemuiserver
    region=260x130+1020+0
    case $menu_extra in
        both) closed=73495a77ed9138f8ffcd0124f70865097fb5d1841f3dd75b6e19daf1f6e89b0d ;;
        eject) region=100x55+1180+0; closed=178f36508aa36c0abee0dc789b052d1d1e973f9f615d121157fc1414aa0a0cfc ;;
        timemachine) closed=16d4b8a30ec208eef6c67ffdb8cb44872bf01f57696977379bfda5756eb030b3 ;;
    esac
    check_region systemuiserver "$region" "$closed"
    x=1260
    for name in "${extras[@]}"; do
        case $menu_extra:$name in
            both:Eject) open_hash=8bb59892bd3ab33c9f1bead473f1e7d7a3c731d7f1947d71e5994b1e48788504 ;;
            both:TimeMachine) open_hash=539e8c2d13ef8712239b5eab2a4a5aa3bca3de0cc6f654566e79d4c2c5afce14 ;;
            eject:Eject) open_hash=ee6e35d03596ca3e029e3e4486276b5d5befcb8a4af76fd9750527c063244e63 ;;
            timemachine:TimeMachine) open_hash=52bd0d2627d0e35436ed390c43e3f17bd86b6be00ec6747e58ea92554f2ab0df ;;
        esac
        open_snap=${name,,}-menu
        first=$(( $(wc -l < "$log") + 1 ))
        mouse "$x,12"
        wait_for_event "OP_ORDER pid=$owner .*place=1$" "$first"
        sleep 1
        snapshot "$open_snap"
        check_region "$open_snap" "$region" "$open_hash"
        front finder "tracking-$name"
        mouse "$x,12"
        sleep 1
        snapshot "dismissed-$name"
        check_region "dismissed-$name" "$region" "$closed"
        kill -0 "$ui"
        menu_apps_alive
        front finder "after-$name"
        x=$((x - 38))
    done
    sample_host
    exit 0
fi
if [[ ${2:-} == controlcenter ]]; then
    # Evaluation only: record how far Apple's ControlCenter gets. Only the desktop surviving is a hard failure.
    mouse 640,398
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
            && tail -n "+$((mark + 1))" "$log" | grep -E "OP_FLUSH pid=$cc_pid " >/dev/null; then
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
    snapshot controlcenter || true
    ops=$logs/controlcenter-ops.txt
    : > "$ops"
    if [[ -n $cc_pid ]]; then
        { tail -n "+$((mark + 1))" "$log" | grep -E " pid=$cc_pid( |$)" || true; } > "$ops"
    fi
    cc_app_log=$logs/ControlCenter/app.log
    cc_windows=$(grep -E ' OP_CREATE ' "$ops" | sed -nE 's/.* wid=([0-9]+).*/\1/p' | sort -u | wc -l || true)
    cc_titles=$(sed -nE 's/.*OP_TITLE .*title="(.*)"$/\1/p' "$ops" | paste -sd, - || true)
    cc_flush=$(sed -nE 's/.*OP_FLUSH .* (pos=\([-0-9]+,[-0-9]+\) size=[0-9]+x[0-9]+).*/\1/p' "$ops" | sort -u | paste -sd' ' - || true)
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
    # Evaluation probes: click each status item, then dismiss. Nothing here may fail the step.
    if [[ $cc_alive == yes && -n $cc_pid ]]; then
        for title in BentoBox WiFi Clock; do
            kill -0 "$cc" 2>/dev/null || break
            lower=${title,,}
            upper=${title^^}
            item_wid=$(sed -nE "s/.*OP_TITLE pid=$cc_pid wid=([0-9]+) title=\"$title\".*/\1/p" "$log" | tail -1 || true)
            item=
            if [[ $item_wid =~ ^[0-9]+$ ]]; then
                item=$(sed -nE "s/.*OP_FLUSH pid=$cc_pid wid=$item_wid pos=\(([-0-9]+),0\) size=([0-9]+)x[0-9]+ .*/\1 \2/p" "$log" | tail -1 || true)
            fi
            if [[ -z $item ]]; then
                echo "CC_${upper}_OPENED=no (no status item found)" | tee -a "$logs/controlcenter-summary.txt"
                continue
            fi
            read -r item_x item_w <<< "$item"
            probe_mark=$(wc -l < "$log")
            mouse "$((item_x + item_w / 2)),12" || true
            opened=no
            for ((n=0; n<25; n++)); do
                if tail -n "+$((probe_mark + 1))" "$log" \
                    | grep -E "(OP_ORDER pid=$cc_pid .*place=1$|OP_CREATE pid=$cc_pid )" >/dev/null; then
                    opened=yes
                    break
                fi
                sleep .2
            done
            sleep 1
            snapshot "cc-$lower-open" || true
            probe_ops=$logs/cc-$lower-ops.txt
            { tail -n "+$((probe_mark + 1))" "$log" | grep -E " pid=$cc_pid( |$)" || true; } > "$probe_ops"
            new_windows=$(sed -nE 's/.*OP_CREATE .* size=([0-9]+x[0-9]+).*/\1/p' "$probe_ops" | paste -sd, - || true)
            if kill -0 "$cc" 2>/dev/null; then probe_alive=yes; else probe_alive=no; fi
            probe_active=$(ws_active_pid || true)
            {
                echo "CC_${upper}_OPENED=$opened"
                echo "CC_${upper}_NEW_WINDOWS=$new_windows"
                echo "CC_${upper}_ALIVE=$probe_alive"
                echo "CC_${upper}_ACTIVE=$probe_active"
            } | tee -a "$logs/controlcenter-summary.txt"
            if [[ $probe_alive == no ]]; then
                cc_crash=$(grep -m1 -F '[crash_trace] signal=' "$cc_app_log" 2>/dev/null || true)
                echo "CONTROLCENTER_CRASH=$cc_crash" | tee -a "$logs/controlcenter-summary.txt"
                break
            fi
            keys 1 -1 || true
            sleep 1
            mouse 640,398 || true
            sleep 1
            snapshot "cc-$lower-dismissed" || true
        done
    fi
    kill -0 "${app_pids[0]}"
    front finder after-controlcenter
    sample_host
    exit 0
fi
mouse 640,398
sleep 1
keys 125 42 34 -34 -42 -125
wait_for_event 'OP_TITLE .*title="Go to Folder"'
sleep 1
# shellcheck disable=SC2046
keys 125 30 -30 -125 $(path_keys /Users/alp/FinderTest)
keys 28 -28
wait_for_event 'OP_TITLE .*title="FinderTest"'
sleep 2
mouse 950,350
keys 125 2 -2 -125 # Icons, including after an interrupted List test
keys 48 -48
sleep 1
snapshot finder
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
wait_for_event 'OP_FLUSH .*size=232x321' 1 225
sleep 1
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep 1
snapshot calculator
front calculator calculator
calc_pid=$(ws_active_pid)
read -r x y < <(sed -nE "s/.*OP_FLUSH pid=$calc_pid .*pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$log" | tail -1)
display_region="52x42+$((x+175))+$((y+30))"
check_menu_frame calculator
menu_action scientific "$calc_pid" 245,12 266,59
menu_action basic "$calc_pid" 245,12 260,36
menu_launch textedit /System/Applications/TextEdit.app/Contents/MacOS/TextEdit "$selection" 'OP_FLUSH.*586x476'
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
wait_for_event 'OP_FLUSH .*size=232x321' "$relaunch_line" 225
sleep 1
keys 3 -3 42 13 -13 -42 4 -4 13 -13
sleep 1
snapshot calculator-relaunch
front calculator relaunched
relaunch_pid=$(ws_active_pid)
test "$relaunch_pid" != "$calc_pid"
read -r x y < <(sed -nE "s/.*OP_FLUSH pid=$relaunch_pid .*pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$log" | tail -1)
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
