#!/usr/bin/env bash
# Sourced by sugarplum-vm-finder.sh after opening FinderTest on the 1280x800 DRM desktop.
# shellcheck disable=SC2154,SC2034
# shellcheck source=harness/sugarplum-vm-apps.sh
source "$stage/sugarplum-vm-apps.sh"
# shellcheck source=harness/sugarplum-vm-readiness.sh
source "$stage/sugarplum-vm-readiness.sh"

menu_apps_alive() {
    local child
    for child in "$app" "${app_pids[@]}"; do
        kill -0 "$child" || return 1
    done
}

menu_launch() {
    local name=$1 executable=$2 images=$3 frame=$4 attempt_dir=$logs/$1
    local event_path=native first started=$SECONDS deadline=0
    mkdir "$attempt_dir"
    first=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    launch "$name" "$executable" "$images" -ApplePersistenceIgnoreState YES
    while :; do
        startup_budget "$name" 1
        menu_apps_alive
        if owner=$(ready_window "${executable##*/}" "$attempt_dir" "$logs/wayland.log" "$first" "$frame"); then
            echo "READY $name pid/wid=$owner"
            return
        fi
        if ((SECONDS - started >= deadline)); then echo "$name startup timed out"; return 1; fi
        sleep .25
    done
}

# SHA-256 of raw RGBA regions on the pinned Big Sur desktop. Menu references
# are from checkpoint 65. Check only the result, avoiding the cursor and caret.
check_region() {
    local image=$1 region=$2 expected=$3 actual
    actual=$(timeout 5 convert "$logs/$image.png" -crop "$region" -depth 8 rgba:- | sha256sum)
    echo "$image $region $actual"
    if [[ ${actual%% *} != "$expected" ]]; then
        echo "Unexpected pixels in $image $region, expected $expected" >&2
        return 1
    fi
}

check_menu_frame() {
    local label=$1 bar
    case $label in
        calculator*|scientific|basic|closed|restored) bar=a24cca8cc0f24dd8f310eeb22ea098424188994c3d3d2f664f273f21efa032b3 ;;
        finder*|list|icons) bar=c18dcffbd07baca16f1c6129db4bd6c9b56c3367ca9e66806acac564bf2571be ;;
        textedit|undone) bar=fea34afe7a72473796ac5f381b129b17d5a450156b3ca57f6ff64c524488431c ;;
    esac
    check_region "$label" 360x24+0+0 "$bar"
    case $label in
        calculator|calculator-relaunch|basic) check_region "$label" "$display_region" 39de72cb907931806afabd46e3c2063c41f030ce6ec9f1889cd3b256a57a8acb ;;
        calculator-return|closed) check_region "$label" "$display_region" 909ee78833cc5d9ecc831af893e2e5526d587a7b44797257aa0355cbe5864544 ;;
        finder|icons) check_region "$label" 190x25+336+240 7c9521aea83639e7064ae5cce48a3ba9578feb3d04849e987a3b965337d6c463 ;;
        finder-return) check_region "$label" 190x25+336+240 931277774deb9911b584562bcdcbe8a7a35b5d007e34e46a4049db2be5730e15 ;;
        scientific) check_region "$label" 320x180+180+170 479c34104567762bc20858f96629902bbacabc143b95bf9d746259387c2c7179 ;;
        # Compare all three names and the selection, excluding IconServices thumbnails.
        list) check_region "$label" 150x65+360+194 15a23650b935a9c60f1aa74fa96308801742dc8a19a5c90f56241d00d75e2e51 ;;
        undone) check_region "$label" 22x20+126+140 3b7b6b175c20904b13e753a8bd76ca1e4e404b9dca127250be5085cc0c15fcea ;;
        restored) check_region "$label" "$display_region" 48b8878162f5d86a972d25b9992c49199930f215056f3d087c50e11417e1ecd0 ;;
        textedit) check_region "$label" 26x20+122+140 b35b1779958fc8a84c75f88b241611b3b8f713126655fdaca1a26c32216aae11 ;;
    esac
}

menu_focus() {
    local label=$1 pid=$2 wid=$3 point=$4 first
    shift 4
    echo "Focus $label pid=$pid wid=$wid at $point"
    mouse "$point"
    first=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    keys "$@"
    sleep .8
    snapshot "$label"
    sample_host
    menu_apps_alive
    check_front "$label" "$pid" "$wid" "$first"
}

check_front() {
    local label=$1 pid=$2 wid=$3 first=$4 active top front
    active=$(sed -nE 's/.*app activated pid=([0-9]+) .*/\1/p' "$logs/wayland.log" | tail -1)
    if [[ $active != "$pid" ]]; then echo "Unexpected active pid=$active"; return 1; fi
    wait_for_event "window flushed pid=$pid wid=$wid " "$first"
    top=$(sed -nE 's/.*window ordered pid=([0-9]+) wid=([0-9]+) place=1$/\1 \2/p' "$logs/wayland.log" | tail -1)
    if [[ -n ${cas_log:-} ]]; then
        front=$(apple_focus_log | sed -nE 's/.*Making App:.* pid:([0-9]+) .*into menu bar owning process.*/\1/p' | tail -1)
    else
        front=$(tail -n "+$((lines+1))" "$lsd" | sed -nE 's/.*tx aqua-set-front pid=([0-9]+) front=Some.*err=0$/\1/p' | tail -1)
    fi
    echo "active=$active top=$top launchservices=$front"
    [[ $top == "$pid $wid" && $front == "$pid" ]]
    check_menu_frame "$label"
}

# The title and item must be separate clicks. Require a newly ordered
# popup for this process, then its dismissal and the command's visible result.
menu_action() {
    local label=$1 pid=$2 title=$3 item=$4 first popup
    echo "Menu $label pid=$pid title=$title item=$item"
    first=$(( $(wc -l < "$log") + 1 ))
    mouse "$title"
    wait_for_event "window ordered pid=$pid wid=[0-9]+ place=1$" "$first"
    popup=$(tail -n "+$first" "$log" | sed -nE "s/.*window ordered pid=$pid wid=([0-9]+) place=1$/\1/p" | head -1)
    sleep .6
    snapshot "$label-open"
    first=$(( $(wc -l < "$log") + 1 ))
    mouse "$item"
    wait_for_event "window ordered pid=$pid wid=$popup place=0$" "$first"
    sleep 1
    snapshot "$label"
    menu_apps_alive
    check_menu_frame "$label"
}

run_menus() {
    local owner finder_pid finder_wid text_pid text_wid calc_pid calc_wid x y first
    local log=$logs/wayland.log
    wait_for_event 'window titled .*title="FinderTest"$' "${first_folder_line:?}"
    read -r finder_pid finder_wid < <(sed -nE 's/.*window titled pid=([0-9]+) wid=([0-9]+) title="FinderTest"$/\1 \2/p' "$log" | tail -1)
    menu_launch textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection" 'window flushed.*pos=\(118,54\).*586x476'
    read -r text_pid text_wid <<< "$owner"
    menu_launch calculator "$stage/media/20G1443/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc" 'window flushed.*size=232x321'
    read -r calc_pid calc_wid <<< "$owner"
    sleep 1
    read -r x y < <(sed -nE "s/.*window flushed pid=$calc_pid wid=$calc_wid pos=\\(([0-9]+),([0-9]+)\\) size=232x321 .*/\\1 \\2/p" "$log" | tail -1)
    local display_region="52x42+$((x+175))+$((y+30))"
    menu_focus calculator "$calc_pid" "$calc_wid" "$((x+179)),$((y+45))" 3 -3 42 13 -13 -42 4 -4 13 -13
    # View > Scientific, then restore Basic before switching applications.
    menu_action scientific "$calc_pid" 245,12 266,59
    menu_action basic "$calc_pid" 245,12 260,36
    # Type B to select Bravo, then switch View to List and back to Icons.
    menu_focus finder "$finder_pid" "$finder_wid" 950,350 48 -48
    menu_action list "$finder_pid" 218,12 249,58
    menu_action icons "$finder_pid" 218,12 249,36
    menu_focus calculator-return "$calc_pid" "$calc_wid" "$((x+179)),$((y+45))" 7 -7
    menu_focus textedit "$text_pid" "$text_wid" 145,185 30 -30 16 -16 22 -22 30 -30
    menu_action undone "$text_pid" 180,12 216,36 # Edit > Undo Typing

    # Close by pointer. Even a modifier release could activate the next
    # keyboard target, so verify ownership before sending any key.
    first=$(( $(wc -l < "$log") + 1 ))
    mouse 132,68
    wait_for_event "window released pid=$text_pid wid=$text_wid$" "$first"
    wait_for_event "app activated pid=$calc_pid previous=Some\($text_pid\)" "$first"
    sleep .8
    snapshot closed
    check_front closed "$calc_pid" "$calc_wid" "$first"
    first=$(( $(wc -l < "$log") + 1 ))
    keys 8 -8 # Append 7 to Calculator's 6 without clicking it.
    sleep .8
    snapshot restored
    check_front restored "$calc_pid" "$calc_wid" "$first"
    menu_focus finder-return "$finder_pid" "$finder_wid" 950,350 30 -30
    send_finder_quit
    wait_for_finder_exit 48
    wait "$app"
    echo 'Three-app focus sequence completed'
}
