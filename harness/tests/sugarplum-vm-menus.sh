#!/usr/bin/env bash
# Sourced by sugarplum-vm-finder.sh after opening FinderTest on the 1280x800 DRM desktop, with every app on Apple's SkyLight.
# sugarplum-vm-desktop-test.sh sources it too, for menu_launch and the pixel checks.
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
    local first started=$SECONDS deadline=0
    mkdir "$attempt_dir"
    first=$(( $(wc -l < "$logs/wayland.log") + 1 ))
    launch "$name" "$executable" "$images" -ApplePersistenceIgnoreState YES
    # The verdict judges the app by the list of when it was ready, since the run closes TextEdit's window.
    if [[ ${launch_readback:-} == 1 ]]; then apps+=("$name@$name-ready"); fi
    while :; do
        startup_budget "$name" 1
        menu_apps_alive
        if owner=$(ready_window "${executable##*/}" "$attempt_dir" "$logs/wayland.log" "$first" "$frame"); then
            echo "READY $name pid/wid=$owner"
            if [[ ${launch_readback:-} == 1 ]]; then apple_skylight_window_list "$sock" "$name-ready" || true; fi
            return
        fi
        if ((SECONDS - started >= deadline)); then
            echo "$name startup timed out"
            if [[ ${launch_readback:-} == 1 ]]; then apple_skylight_window_list "$sock" "$name-ready" || true; fi
            return 1
        fi
        sleep .25
    done
}

# The desktop screenshot is in backing pixels. All crop arguments are points.
desktop_scale() {
    local dimensions
    dimensions=$(timeout 5 identify -format '%wx%h' "$1") || return 1
    case $dimensions in
        1280x800) echo 1 ;;
        2560x1600) echo 2 ;;
        *) echo "Unexpected desktop size $dimensions" >&2; return 1 ;;
    esac
}

desktop_crop() {
    local scale=$1
    [[ $2 =~ ^([0-9]+)x([0-9]+)\+([0-9]+)\+([0-9]+)$ ]] || return 1
    printf '%dx%d+%d+%d' "$((BASH_REMATCH[1]*scale))" "$((BASH_REMATCH[2]*scale))" \
        "$((BASH_REMATCH[3]*scale))" "$((BASH_REMATCH[4]*scale))"
}

# SHA-256 of raw RGBA crops at 1x and 2x, respectively. Each scale
# rasterizes glyphs independently. Avoid the cursor and caret.
check_region() {
    local image=$1 region=$2 expected=$3 actual scale
    scale=$(desktop_scale "$logs/$image.png") || return 1
    if ((scale == 2)); then expected=${4:?missing 2x reference for $image}; fi
    region=$(desktop_crop "$scale" "$region") || return 1
    actual=$(timeout 5 convert "$logs/$image.png" -crop "$region" -depth 8 rgba:- | sha256sum)
    echo "$image $region $actual"
    if [[ ${actual%% *} != "$expected" ]]; then
        echo "Unexpected pixels in $image $region, expected $expected, got ${actual%% *}" >&2
        # SUGARPLUM_HARNESS_PIXEL_REPORT=1: keep going and count it, so one run reports every mismatch. The
        # runner that sets up pixel_report_exit fails at its end.
        if [[ ${SUGARPLUM_HARNESS_PIXEL_REPORT:-} == 1 ]]; then
            pixel_mismatches=$((pixel_mismatches + 1))
            return 0
        fi
        return 1
    fi
}
pixel_mismatches=0
# For a runner's EXIT trap: with SUGARPLUM_HARNESS_PIXEL_REPORT=1 a run that otherwise passed fails here if any pixel check did not match.
pixel_report_exit() {
    local status=$?
    if ((status == 0 && pixel_mismatches > 0)); then
        echo "$pixel_mismatches pixel checks did not match (SUGARPLUM_HARNESS_PIXEL_REPORT=1)" >&2
        exit 1
    fi
}

check_menu_frame() {
    local label=$1
    local -a bar
    case $label in
        calculator*|scientific|basic|closed|restored) bar=(a24cca8cc0f24dd8f310eeb22ea098424188994c3d3d2f664f273f21efa032b3
            cdb61856d3e6ce19e54d9ac91847681fc12adc9abea86446db6884acbc3a6f4b) ;;
        finder*|list|icons) bar=(c18dcffbd07baca16f1c6129db4bd6c9b56c3367ca9e66806acac564bf2571be
            fde1e8d2dc22ff591e492d555d3f995bb98ffab464c1b551e8b1306604bff152) ;;
        textedit|undone) bar=(fea34afe7a72473796ac5f381b129b17d5a450156b3ca57f6ff64c524488431c
            f7c926587d1466edecaa82f90bdc24ec06a37eafa62e832c42247268a026c615) ;;
    esac
    check_region "$label" 360x24+0+0 "${bar[@]}"
    case $label in
        calculator|calculator-relaunch|basic) check_region "$label" "$display_region" \
            39de72cb907931806afabd46e3c2063c41f030ce6ec9f1889cd3b256a57a8acb \
            1daa6906045eedd961cfc59687f4189661127c3e05049647a3f2859ff4a6794f ;;
        calculator-return|closed) check_region "$label" "$display_region" \
            909ee78833cc5d9ecc831af893e2e5526d587a7b44797257aa0355cbe5864544 \
            224325581a621d4a349b6941a58c96b3d683ff832c154dc7ce62b2e9e6a9e268 ;;
        # On Apple's SkyLight Finder's sidebar is about 15 points wider than it was on ours, so the content of its window is
        # that much further right.
        finder|icons) check_region "$label" 190x25+351+240 \
            7c9521aea83639e7064ae5cce48a3ba9578feb3d04849e987a3b965337d6c463 \
            9fbf1690e6cea0d4a98bf69cd84c1289b3c55722385a21c23458a6159835bbac ;;
        finder-return) check_region "$label" 190x25+351+240 \
            931277774deb9911b584562bcdcbe8a7a35b5d007e34e46a4049db2be5730e15 \
            713d0f70c13b5f467a6dfbaa71c0f354f13027b91196d3407872bbb892b66db5 ;;
        scientific) check_region "$label" 320x180+180+170 \
            479c34104567762bc20858f96629902bbacabc143b95bf9d746259387c2c7179 \
            dbb6e2c58f27d5fc95c3ca72ed8fff06f68d29115e71336adb9739aeac0b088b ;;
        # Compare all three names and the selection, excluding IconServices thumbnails.
        list) check_region "$label" 150x65+375+194 \
            15a23650b935a9c60f1aa74fa96308801742dc8a19a5c90f56241d00d75e2e51 \
            71bf333bd11cd560cc9f736e2d2737d32ffb22867a425e604b5341550680697d ;;
        undone) check_region "$label" 22x20+126+140 \
            3b7b6b175c20904b13e753a8bd76ca1e4e404b9dca127250be5085cc0c15fcea \
            620cb83b4f6e9c091d08b6965c8cbb5ebc479877ae68831297036a400728f1ad ;;
        restored) check_region "$label" "$display_region" \
            48b8878162f5d86a972d25b9992c49199930f215056f3d087c50e11417e1ecd0 \
            d6adaf83b8e5764c15c0d8f9cd2b7c5c2cf16e36fc57f0b58a2fab755e25df76 ;;
        textedit) check_region "$label" 26x20+122+140 \
            b35b1779958fc8a84c75f88b241611b3b8f713126655fdaca1a26c32216aae11 \
            7ae3fecc3b0def2d14a568a68237d94e28e34d4a3fa0611272c6e850226baf86 ;;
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

# The app PID is in front with its window WID on top, in WindowServer and in LaunchServices, and the snapshot is right. SIGN
# is what the server must have logged since line FIRST: `flushed` after input that changes the window, or `ordered` for a
# window that only came to the front, because an app on Apple's SkyLight sends no frame of a window that looks the same.
check_front() { # LABEL PID WID FIRST [SIGN]
    local label=$1 pid=$2 wid=$3 first=$4 sign=${5:-flushed} active top front
    active=$(sed -nE 's/.*app activated pid=([0-9]+) .*/\1/p' "$logs/wayland.log" | tail -1)
    if [[ $active != "$pid" ]]; then echo "Unexpected active pid=$active"; return 1; fi
    case $sign in
        flushed) wait_for_event "window flushed pid=$pid wid=$wid " "$first" ;;
        ordered) wait_for_event "window ordered pid=$pid wid=$wid place=1$" "$first" ;;
        *) echo "check_front: unknown sign $sign" >&2; return 1 ;;
    esac || return 1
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

# HIToolbox tracks the menu itself and gives each menu window level 101 whenever it opens it, so the popup is the
# window of this process that gets that level after the click, and it is ordered out (twice, about 240 ms apart) when
# the menu closes.
wait_for_popup() { # FIRST_LINE PID: print the popup's window number
    local first=$1 pid=$2
    wait_for_event "window level set pid=$pid wid=[0-9]+ level=101$" "$first" || return 1
    tail -n "+$first" "$log" | sed -nE "s/.*window level set pid=$pid wid=([0-9]+) level=101$/\1/p" | head -1
}

# The title and item must be separate clicks. Require a newly opened
# popup for this process, then its dismissal and the command's visible result.
menu_action() {
    local label=$1 pid=$2 title=$3 item=$4 first popup
    echo "Menu $label pid=$pid title=$title item=$item"
    first=$(( $(wc -l < "$log") + 1 ))
    mouse "$title"
    popup=$(wait_for_popup "$first" "$pid")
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

# Press on the title, drag to the item and release there (#62): one gesture opens the menu and chooses the item.
menu_drag() {
    local label=$1 pid=$2 title=$3 item=$4 first popup
    echo "Menu drag $label pid=$pid title=$title item=$item"
    first=$(( $(wc -l < "$log") + 1 ))
    mouse "$title,$item"
    popup=$(wait_for_popup "$first" "$pid")
    wait_for_event "window ordered pid=$pid wid=$popup place=0$" "$first"
    sleep 1
    snapshot "$label-drag"
    menu_apps_alive
    check_menu_frame "$label"
}

run_menus() {
    local owner finder_pid finder_wid text_pid text_wid calc_pid calc_wid x y first
    local log=$logs/wayland.log
    wait_for_event 'window titled .*title="FinderTest"$' "${first_folder_line:?}"
    read -r finder_pid finder_wid < <(sed -nE 's/.*window titled pid=([0-9]+) wid=([0-9]+) title="FinderTest"$/\1 \2/p' "$log" | tail -1)
    # TextEdit first draws its document window at 586x476 and then makes it 601x491.
    menu_launch textedit "$stage/textedit/TextEdit.app/Contents/MacOS/TextEdit" "$selection:$apple_skylight" 'window flushed.*pos=\(118,54\).*601x491'
    read -r text_pid text_wid <<< "$owner"
    menu_launch calculator "$stage/media/20G1443/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" "$calc:$apple_skylight" 'window flushed.*size=232x321'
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
    # The same choice made by dragging from the title to the item in one press.
    menu_drag list "$finder_pid" 218,12 249,58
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
    check_front closed "$calc_pid" "$calc_wid" "$first" ordered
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

# `just vm-test menu-perf`: first click File, Edit, View, Go, Window and Help in turn, as fast as a hand can and
# several times over, with no wait between clicks. Then open File, Edit and View one at a time, several rounds, and sweep
# the pointer over View's items while it is open. The compositor's own log timestamps give the times
# (sugarplum-vm-menu-perf.py), so helper startup and SSH latency do not count. Budgets, rounds and the sweep length
# come from SUGARPLUM_HARNESS_MENU_* (docs/ENVIRONMENT_VARIABLES.md).
run_menu_perf() {
    local log=$logs/wayland.log finder_pid finder_wid popup first perf_first skylight_first round title status=0
    local rounds=${SUGARPLUM_HARNESS_MENU_PERF_ROUNDS:-2} sweep_seconds=${SUGARPLUM_HARNESS_MENU_PERF_SWEEP_SECONDS:-3}
    local -a titles=("124,12" "165,12" "218,12") # File, Edit, View
    wait_for_event 'window titled .*title="FinderTest"$' "${first_folder_line:?}"
    read -r finder_pid finder_wid < <(sed -nE 's/.*window titled pid=([0-9]+) wid=([0-9]+) title="FinderTest"$/\1 \2/p' "$log" | tail -1)
    # Click into the Finder window so its menu bar is the one showing, then let the desktop settle.
    mouse 950,350
    sleep 2
    snapshot menu-perf-before
    # Rapid fire: Finder's File, Edit, View, Go, Window and Help titles, one click after another.
    local rapid_first rapid_repeats=${SUGARPLUM_HARNESS_MENU_PERF_RAPID_REPEATS:-5}
    rapid_first=$(( $(wc -l < "$log") + 1 ))
    aqua_input 90 rapid --repeats "$rapid_repeats" --gap "${SUGARPLUM_HARNESS_MENU_PERF_RAPID_GAP:-0.1}" "$log" 120,12 162,12 206,12 256,12 294,12 363,12
    sleep 4 # Anything the app still has queued shows up in this window.
    snapshot menu-perf-rapid-after
    tail -n "+$rapid_first" "$log" > "$logs/menu-perf-rapid-wayland.log"
    # Judged against RAPID_BACKLOG_BUDGET_S in the analyzer (2.0 s).
    python3 -I "$stage/sugarplum-vm-menu-perf.py" --rapid --expect-opens "$((rapid_repeats * 6))" \
        "$logs/menu-perf-rapid-wayland.log" || status=$?
    keys 1 -1 # Close whatever menu is left open.
    sleep 1
    menu_apps_alive
    # Bar sweep: open File, then move along the bar with no button down. Each title's menu should open.
    local bar_first bar_status=0
    bar_first=$(( $(wc -l < "$log") + 1 ))
    mouse 124,12
    wait_for_event "window level set pid=$finder_pid wid=[0-9]+ level=101$" "$bar_first" 60
    aqua_input 30 sweep --seconds 5 --period 5 --rate 60 "$log" 124,12 395,12
    sleep 1
    keys 1 -1
    sleep 1
    # From the rapid burst on, so the windows AppKit kept from it are known. Only the sweep is judged.
    tail -n "+$rapid_first" "$log" > "$logs/menu-perf-bar-wayland.log"
    python3 -I "$stage/sugarplum-vm-menu-perf.py" --bar-sweep --first-line "$((bar_first - rapid_first))" \
        --open-budget-ms "${SUGARPLUM_HARNESS_MENU_SWITCH_BUDGET_MS:-750}" \
        "$logs/menu-perf-bar-wayland.log" || status=$?
    menu_apps_alive
    perf_first=$(( $(wc -l < "$log") + 1 ))
    local slow_offset=$((perf_first - rapid_first))
    for ((round=1; round<=rounds; round++)); do
        for title in "${titles[@]}"; do
            echo "Menu perf round=$round title=$title"
            first=$(( $(wc -l < "$log") + 1 ))
            mouse "$title"
            # Allow far longer than the budget, so a slow menu is measured instead of reported as missing.
            wait_for_event "window level set pid=$finder_pid wid=[0-9]+ level=101$" "$first" 60
            popup=$(tail -n "+$first" "$log" | sed -nE "s/.*window level set pid=$finder_pid wid=([0-9]+) level=101$/\1/p" | head -1)
            sleep .6 # Let the menu's first full frame land.
            if [[ $title == 218,12 && $round -le 2 ]]; then
                # View: as Icons, as List, as Columns and as Gallery sit about 22 points apart from y=36.
                aqua_input 30 sweep --seconds "$sweep_seconds" --period 0.4 --rate 60 "$log" 249,36 249,102
                sleep .4
            fi
            if ((round == 1)); then snapshot "menu-perf-$title-open"; fi
            first=$(( $(wc -l < "$log") + 1 ))
            keys 1 -1 # Escape closes the menu without choosing.
            wait_for_event "window ordered pid=$finder_pid wid=$popup place=0$" "$first" 30
            sleep .6
            menu_apps_alive
        done
    done
    # Start at the rapid burst, so the windows AppKit kept from it are known. Only later clicks are judged.
    tail -n "+$rapid_first" "$log" > "$logs/menu-perf-wayland.log"
    python3 -I "$stage/sugarplum-vm-menu-perf.py" \
        --open-budget-ms "${SUGARPLUM_HARNESS_MENU_OPEN_BUDGET_MS:-500}" \
        --gap-budget-ms "${SUGARPLUM_HARNESS_MENU_GAP_BUDGET_MS:-400}" --first-line "$slow_offset" \
        --expect-opens "$((rounds * ${#titles[@]}))" --expect-sweeps "$(( rounds < 2 ? rounds : 2 ))" \
        "$logs/menu-perf-wayland.log" || status=$?
    send_finder_quit
    wait_for_finder_exit 48
    wait "$app"
    return "$status"
}
