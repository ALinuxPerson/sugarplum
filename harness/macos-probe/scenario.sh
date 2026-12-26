#!/bin/bash
# Runs in the Big Sur guest (bash 3.2, python3 from the Command Line Tools). Scenario runner for the
# probe: repeats the Debian `paired` steps on real macOS (with the SkyLight tracer in TextEdit and
# Calculator) and records the audit T-4 event-tap scenarios.
#
#   ./scenario.sh [--trace] [--ws-dtrace | --ws-dtrace-script NAME.d] [--client-dtrace APPNAME [--client-dtrace-script NAME.d]] [--trace-launched] [--trace-dock] [--app-arg ARG]... [--reset each|once|none]
#                 [--reset-keep NAME]... [--out DIR] SCENARIO...
#
# Scenarios: paired click double-click drag keys-modifiers dead-key layout-key scroll menu-open menu-calculator status-items sheet
# modal activation-launch activation-clicks close-key ordering-textedit ordering-finder ordering-raw
# (see README.md, "Scenarios"). --trace launches TextEdit and Calculator through `launch.sh --trace`
# (and without it `open`) go through launch.sh, which needs sudo: SUGARPLUM_HARNESS_SUDO_PASSWORD must be set.
# Output: DIR (default ~/sugarplum-probe/scenarios/<time>/) with, per scenario, <s>-tap.jsonl,
# <s>-windows-before.json (windows --all), <s>-windows-after.json, <s>-*.png, and trace/ with the
# tracer's <procname>-<pid>.jsonl of the apps this run launched. --client-dtrace APPNAME runs client-transactions.d (or
# --client-dtrace-script NAME.d, which needs it) on that app (client-dtrace-APPNAME.txt). --ws-dtrace runs ws-activation.d on
# WindowServer for the whole run (ws-dtrace.txt); --trace-launched sets the tracer in the launchd user domain
# for the run (trace-launched/: apps that Dock clicks and `open` start). The activation scenarios write
# <s>-steps.log and <s>-probe-state.jsonl. Before each scenario (--reset each, the default; once = before the
# first only; none) reset.sh puts the VM in a reproducible state (<out>/reset-<scenario>/, wall times in resets.log);
# --trace-dock restarts the Dock under the tracer after each reset (<out>/trace-dock/). One line per step; the first failed
# probectl call stops the run with a non-zero status.
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
probectl="$here/probectl.py"
trace=0
ws_dtrace=0
ws_dtrace_script=ws-activation.d
client_dtrace_app=""
client_dtrace_script=client-transactions.d
client_dtrace_script_given=0
trace_launched=0
trace_dock=0
reset_mode=each
reset_keeps=()
app_args=()
out=""
scenarios=()
while [[ $# -gt 0 ]]; do
    case "$1" in
    --trace) trace=1 ;;
    --ws-dtrace) ws_dtrace=1 ;;
    --ws-dtrace-script) ws_dtrace_script=$2; ws_dtrace=1; shift ;;
    --client-dtrace) client_dtrace_app=$2; shift ;;
    --client-dtrace-script) client_dtrace_script=$2; client_dtrace_script_given=1; shift ;;
    --trace-launched) trace_launched=1 ;;
    --trace-dock) trace_dock=1 ;;
    --app-arg) app_args+=("$2"); shift ;;
    --reset) reset_mode=$2; shift ;;
    --reset-keep) reset_keeps+=(--keep "$2"); shift ;;
    --out) out=$2; shift ;;
    -*) echo "scenario.sh: unknown option $1" >&2; exit 2 ;;
    *) scenarios+=("$1") ;;
    esac
    shift
done
if [[ $client_dtrace_script_given == 1 && -z $client_dtrace_app ]]; then
    echo "scenario.sh: --client-dtrace-script needs --client-dtrace APPNAME" >&2
    exit 2
fi
[[ ${#scenarios[@]} -gt 0 ]] || { echo "usage: scenario.sh [--trace] [--ws-dtrace | --ws-dtrace-script NAME.d] [--client-dtrace APPNAME [--client-dtrace-script NAME.d]] [--trace-launched] [--trace-dock] [--app-arg ARG]... [--reset each|once|none] [--reset-keep NAME] [--out DIR] SCENARIO..." >&2; exit 2; }
case "$reset_mode" in each|once|none) ;; *) echo "scenario.sh: --reset takes each, once or none" >&2; exit 2 ;; esac
out=${out:-$here/scenarios/$(date +%Y%m%d-%H%M%S)}
mkdir -p "$out/trace"
out=$(cd "$out" && pwd)
run_start_marker="$out/.run-start"
touch "$run_start_marker"
[[ -n ${SUGARPLUM_HARNESS_SUDO_PASSWORD:-} ]] || {
    echo "scenario.sh: set SUGARPLUM_HARNESS_SUDO_PASSWORD (launch.sh uses sudo for launchctl asuser, with or without --trace)" >&2
    exit 2
}
echo "scenario.sh: output in $out"

reply=""
traced=()   # "pid:tracedir" for every app this run launched with the tracer

pc() {
    if ! reply=$("$probectl" "$@" 2>&1); then
        echo "FAIL: probectl $*" >&2
        printf '%s\n' "$reply" >&2
        exit 1
    fi
    echo "  ok: probectl $*"
}
step() { echo "STEP $*"; }
nap() { sleep "${1:-0.6}"; }

# ---- Do Not Disturb ----
# A notification banner in the top-right corner can cover Calculator and swallow the events meant for it, so a run
# turns Do Not Disturb on and restores the previous state on exit. The keys are written in the GUI session's
# domain (launchctl asuser, as launch.sh does) so the running NotificationCenter sees them; restarting
# NotificationCenter makes it reread them and also dismisses any banner that is showing.
. "$here/common.sh"
dnd_defaults() { as_root launchctl asuser "$gui_uid" sudo -u "$gui_user" /usr/bin/defaults -currentHost "$@" </dev/null; }
dnd_domain=com.apple.notificationcenterui
dnd_saved=0
dnd_old_flag="" dnd_old_date=""
dnd_restart() { notification_center_restart; }
dnd_on() {
    step "Do Not Disturb on"
    dnd_old_flag=$(dnd_defaults read "$dnd_domain" doNotDisturb 2>/dev/null) || dnd_old_flag=""
    dnd_old_date=$(dnd_defaults read "$dnd_domain" doNotDisturbDate 2>/dev/null) || dnd_old_date=""
    dnd_saved=1
    dnd_defaults write "$dnd_domain" doNotDisturb -boolean true
    dnd_defaults write "$dnd_domain" doNotDisturbDate -date "$(date -u +"%Y-%m-%d %H:%M:%S +0000")"
    dnd_restart
    sleep 1
}
dnd_restore() {
    [[ $dnd_saved -eq 1 ]] || return 0
    dnd_saved=0
    step "Do Not Disturb restored"
    if [[ -n $dnd_old_flag ]]; then
        dnd_defaults write "$dnd_domain" doNotDisturb -boolean "$([[ $dnd_old_flag == 1 ]] && echo true || echo false)" ||
            echo "scenario.sh: warning: could not restore doNotDisturb" >&2
    else
        dnd_defaults delete "$dnd_domain" doNotDisturb || echo "scenario.sh: warning: could not delete doNotDisturb" >&2
    fi
    if [[ -n $dnd_old_date ]]; then
        dnd_defaults write "$dnd_domain" doNotDisturbDate -date "$dnd_old_date" ||
            echo "scenario.sh: warning: could not restore doNotDisturbDate" >&2
    else
        dnd_defaults delete "$dnd_domain" doNotDisturbDate || echo "scenario.sh: warning: could not delete doNotDisturbDate" >&2
    fi
    dnd_restart
}
trap cleanup_all EXIT   # cleanup_all is defined below, before the first scenario

# ---- virtual key codes (macOS) ----
kc() {
    case "$1" in
    a) echo 0 ;; s) echo 1 ;; d) echo 2 ;; f) echo 3 ;; h) echo 4 ;; g) echo 5 ;; z) echo 6 ;; x) echo 7 ;;
    c) echo 8 ;; v) echo 9 ;; b) echo 11 ;; q) echo 12 ;; w) echo 13 ;; e) echo 14 ;; r) echo 15 ;;
    y) echo 16 ;; t) echo 17 ;; 1) echo 18 ;; 2) echo 19 ;; 3) echo 20 ;; 4) echo 21 ;; 6) echo 22 ;;
    5) echo 23 ;; =) echo 24 ;; 9) echo 25 ;; 7) echo 26 ;; 8) echo 28 ;; 0) echo 29 ;; o) echo 31 ;;
    u) echo 32 ;; i) echo 34 ;; p) echo 35 ;; l) echo 37 ;; j) echo 38 ;; k) echo 40 ;; n) echo 45 ;;
    m) echo 46 ;; ' ') echo 49 ;;
    *) echo "scenario.sh: no key code for '$1'" >&2; exit 2 ;;
    esac
}
KEY_RETURN=36 KEY_DELETE=51 KEY_ESCAPE=53 KEY_F2=120 KEY_RIGHT=124 KEY_DOWN=125
KEY_CAPS=57 KEY_RSHIFT=60

key() { pc post key "$1" ${2:+--flags "$2"}; }                   # key CODE [flags]
mod_down() { pc post key "$1" --down-only --flags "$2"; }         # mod_down CODE flag
mod_up() { pc post key "$1" --up-only; }
type_text() {
    local text=$1 flags=${2:-} i
    for ((i = 0; i < ${#text}; i++)); do key "$(kc "${text:i:1}")" "$flags"; done
}
click() { pc post click "$1" "$2" ${3:+--flags "$3"} ${4:+--count "$4"}; }   # click X Y [flags] [count]
drag() { pc post drag "$@"; }                                                                  # drag X1 Y1 X2 Y2 [options]

# ---- app switching by click ----
# A posted click into an inactive app does not always activate it on Big Sur. switch_click APP X Y [flags] clicks, polls
# `probectl.py apps` (the `active` flag of the app with APP's pid) for ~1 s, and when the app is not frontmost
# falls back to `probectl.py activate-app --pid PID` (reply field `frontmost_pid` must then be PID, else the run
# fails). Every call appends "time app pid x y click|fallback" to <out>/<scenario>-activation.log.
cur_scenario=run
app_is_active() {   # app_is_active PID: 0 when `apps` reports it active
    local reply_apps
    reply_apps=$("$probectl" apps) || { echo "FAIL: probectl apps" >&2; exit 1; }
    printf '%s' "$reply_apps" | python3 -c '
import json, sys
pid = int(sys.argv[1])
sys.exit(0 if any(a.get("pid") == pid and a.get("active") for a in json.load(sys.stdin).get("apps", [])) else 1)
' "$1"
}
switch_click() {
    local app=$1 x=$2 y=$3 flags=${4:-} pid how=click i
    pid=$(pgrep -n -x "$app") || { echo "FAIL: $app is not running" >&2; exit 1; }
    click "$x" "$y" "$flags"
    for i in 1 2 3 4 5; do
        if app_is_active "$pid"; then break; fi
        if [[ $i -eq 5 ]]; then
            step "activation fallback: $app pid $pid not frontmost after click, using activate-app"
            pc activate-app --pid "$pid"
            printf '%s' "$reply" | python3 -c '
import json, sys
sys.exit(0 if json.load(sys.stdin).get("frontmost_pid") == int(sys.argv[1]) else 1)
' "$pid" || { echo "FAIL: $app pid $pid is still not frontmost after activate-app" >&2; exit 1; }
            how=fallback
        fi
        sleep 0.2
    done
    echo "$(date +%H:%M:%S) $app $pid $x $y $how" >>"$out/$cur_scenario-activation.log"
}

# ---- windows ----
# winfind OWNER: sets W_ID W_X W_Y W_W W_H to the largest on-screen layer-0 window of OWNER.
# Waits up to 10 s; returns 1 if there is none.
winfind() {
    local owner=$1 i line
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do
        pc windows >/dev/null
        line=$(printf '%s' "$reply" | python3 -c '
import json, sys
owner = sys.argv[1]
best = None
for w in json.load(sys.stdin).get("windows", []):
    b = w.get("bounds") or {}
    if w.get("owner_name") != owner or w.get("layer") != 0 or not w.get("onscreen"):
        continue
    area = b.get("Width", 0) * b.get("Height", 0)
    if area > 0 and (best is None or area > best[0]):
        best = (area, w["number"], b["X"], b["Y"], b["Width"], b["Height"])
if best:
    print("%d %d %d %d %d" % best[1:])
' "$owner")
        if [[ -n $line ]]; then
            read -r W_ID W_X W_Y W_W W_H <<<"$line"
            echo "  window $owner: wid=$W_ID origin=($W_X,$W_Y) size=${W_W}x${W_H}"
            return 0
        fi
        sleep 0.5
    done
    return 1
}
# count_windows OWNER: prints the number of on-screen layer-0 windows of OWNER and any window name "Open".
count_windows() {
    pc windows >/dev/null
    printf '%s' "$reply" | python3 -c '
import json, sys
owner = sys.argv[1]
ws = [w for w in json.load(sys.stdin).get("windows", []) if w.get("owner_name") == owner and w.get("layer") == 0 and w.get("onscreen")]
print(len(ws), 1 if any(w.get("name") == "Open" for w in ws) else 0)
' "$1"
}

# ---- launching ----
launch_app() {   # launch_app NAME APP_PATH -> sets APP_PID
    local name=$1 app=$2 log="$out/launch-$1.log" dir
    local args=(--relaunch)
    [[ $trace -eq 0 ]] || args+=(--trace)
    step "launch $name (trace=$trace)"
    # --app-arg ARG (repeatable) reaches every app launched here, for example -NSWindowHostsLayersInWindowServer NO,
    # which our Darling runners pass (audit S-1). launch.sh then starts the binary directly instead of through `open`.
    APP_PID=$("$here/launch.sh" "${args[@]}" "$app" ${app_args[@]+-- "${app_args[@]}"} 2>"$log") || { echo "FAIL: launch.sh $app" >&2; cat "$log" >&2; exit 1; }
    APP_PID=$(printf '%s\n' "$APP_PID" | tail -n 1)
    echo "  $name pid=$APP_PID"
    if [[ $trace -eq 1 ]]; then
        dir=$(sed -n 's/.*trace dir is //p' "$log" | tail -n 1)
        traced+=("$APP_PID:${dir:-/tmp/sugarplum-trace}")
    fi
    nap 1.5
}
ensure_probe() {
    local i
    if "$probectl" ping >/dev/null 2>&1; then return 0; fi
    step "start SugarplumProbe"
    "$here/launch.sh" --relaunch "$here/SugarplumProbe.app" >/dev/null
    for i in 1 2 3 4 5 6 7 8 9 10; do
        if "$probectl" ping >/dev/null 2>&1; then return 0; fi
        sleep 1
    done
    pc ping
}
# ensure_textedit: TextEdit running with one plain untitled document window (Cmd+N when only the open panel,
# or nothing, is showing).
ensure_textedit() {
    local n panel
    pgrep -x TextEdit >/dev/null || launch_app TextEdit /System/Applications/TextEdit.app
    pc activate-app --bundle-id com.apple.TextEdit
    nap
    read -r n panel <<<"$(count_windows TextEdit)"
    if [[ $n -eq 0 || $panel -eq 1 ]]; then
        step "TextEdit has no document window: Cmd+N"
        key "$(kc n)" cmd
        nap 1
    fi
    winfind TextEdit || { echo "FAIL: no TextEdit window" >&2; exit 1; }
}
# text_point: click point inside TextEdit's text area (same proportions as the Debian 586x476 window: 382,131).
text_point() { TX=$((W_X + W_W * 65 / 100)); TY=$((W_Y + W_H * 275 / 1000)); }

# ---- scenario wrapper ----
cap_owner=TextEdit
run_scenario() {
    local s=$1 fn
    cur_scenario=$s
    fn=sc_${s//-/_}
    declare -F "$fn" >/dev/null || { echo "scenario.sh: unknown scenario $s" >&2; exit 2; }
    echo "=== scenario $s"
    if [[ $skip_next_reset -eq 1 ]]; then skip_next_reset=0; else maybe_reset "$s"; fi
    ensure_probe
    ws_dtrace_check || true
    cap_owner=TextEdit
    if declare -F "prep_${s//-/_}" >/dev/null; then "prep_${s//-/_}"; fi
    start_client_dtrace || true
    pc windows --all --detail; printf '%s\n' "$reply" >"$out/$s-windows-before.json"
    pc tap-start "$out/$s-tap.jsonl"
    "$fn"
    nap 0.8
    pc tap-stop
    pc windows --all --detail; printf '%s\n' "$reply" >"$out/$s-windows-after.json"
    if winfind "$cap_owner"; then pc capture "$W_ID" "$out/$s-final.png"; else echo "  no $cap_owner window to capture"; fi
}

# ---- paired ----
calc_display() { winfind Calculator; CX=$((W_X + 179)); CY=$((W_Y + 45)); }
capture_of() { if winfind "$1"; then pc capture "$W_ID" "$out/paired-$2.png"; fi; }

# Park Calculator top-right of the desktop, clear of TextEdit (which grows by +82,+68 in the resize step) and above
# the Dock: drag its title bar so its origin is about (840,60), then fail unless it moved there. Do Not Disturb keeps
# banners out of that corner.
CALC_PARK_X=840 CALC_PARK_Y=60
separate_windows() {
    local tx ty tw th
    winfind TextEdit; tx=$W_X; ty=$W_Y; tw=$W_W; th=$W_H
    winfind Calculator
    step "park Calculator at ($CALC_PARK_X,$CALC_PARK_Y)"
    drag $((W_X + W_W / 2)) $((W_Y + 8)) $((CALC_PARK_X + W_W / 2)) $((CALC_PARK_Y + 8))
    nap
    winfind Calculator
    if ((W_X < CALC_PARK_X - 20 || W_X > CALC_PARK_X + 20 || W_Y < CALC_PARK_Y - 20 || W_Y > CALC_PARK_Y + 20)); then
        echo "FAIL: Calculator did not move to ($CALC_PARK_X,$CALC_PARK_Y): it is at ($W_X,$W_Y)" >&2
        exit 1
    fi
    # TextEdit's right and bottom edges after the +82,+68 resize, with a margin
    if ((tx + tw + 82 + 10 > W_X && ty + th + 68 + 10 > W_Y)); then
        echo "FAIL: Calculator at ($W_X,$W_Y) would overlap TextEdit ($tx,$ty ${tw}x$th) after its resize" >&2
        exit 1
    fi
}

sc_paired() {
    local nx ny
    cap_owner=Calculator
    # prep_paired launched and arranged both apps before the tap started.
    step "type 1 + 1 = in Calculator"
    calc_display; switch_click Calculator "$CX" "$CY"
    key "$(kc 1)"; mod_down 56 shift; key "$(kc '=')" shift; mod_up 56; key "$(kc 1)"; key "$(kc '=')"
    step "hold right shift, click TextEdit, type a q u a, release"
    mod_down "$KEY_RSHIFT" shift
    winfind TextEdit; text_point; switch_click TextEdit "$TX" "$TY" shift
    type_text aqua shift
    mod_up "$KEY_RSHIFT"
    nap; capture_of TextEdit held-shift
    step "delete x4, click Calculator"
    for nx in 1 2 3 4; do key "$KEY_DELETE"; done
    calc_display; switch_click Calculator "$CX" "$CY"
    step "Caps Lock on in Calculator, type in TextEdit"
    key "$KEY_CAPS"
    winfind TextEdit; text_point; switch_click TextEdit "$TX" "$TY"
    type_text aqua
    nap; capture_of TextEdit caps-lock
    key "$KEY_CAPS"
    for nx in 1 2 3 4; do key "$KEY_DELETE"; done
    step "click TextEdit, type 'aqua text'"
    winfind TextEdit; text_point; switch_click TextEdit "$TX" "$TY"
    type_text "aqua text"
    nap; capture_of TextEdit typed
    step "drag TextEdit's bottom-right corner by (+82,+68)"
    winfind TextEdit; nx=$((W_X + W_W - 2)); ny=$((W_Y + W_H - 2))
    drag "$nx" "$ny" $((nx + 82)) $((ny + 68))
    nap; capture_of TextEdit resized
    step "Cmd+Z, click TextEdit's close button"
    key "$(kc z)" cmd
    winfind TextEdit; click $((W_X + 14)) $((W_Y + 14))
    nap 1
    if [[ $(count_windows TextEdit | cut -d' ' -f1) -gt 0 ]]; then
        step "save sheet showing: Cmd+Delete (Delete)"
        key "$KEY_DELETE" cmd
        wait_textedit_document_gone
    fi
    step "click Calculator, type 2 + 3 ="
    calc_display; switch_click Calculator "$CX" "$CY"
    key "$(kc 2)"; mod_down 56 shift; key "$(kc '=')" shift; mod_up 56; key "$(kc 3)"; key "$(kc '=')"
    nap; capture_of Calculator calculator-return
}
# wait_textedit_document_gone: polls up to ~3 s until TextEdit has no document window (an Open panel does not count).
wait_textedit_document_gone() {
    local i n panel
    for i in 1 2 3 4 5 6; do
        read -r n panel <<<"$(count_windows TextEdit)"
        if [[ $n -eq 0 || ($n -eq 1 && $panel -eq 1) ]]; then return 0; fi
        sleep 0.5
    done
    echo "FAIL: TextEdit still has $n window(s) after Cmd+Delete on the save sheet" >&2
    exit 1
}
prep_paired() {
    cap_owner=Calculator
    pkill -x TextEdit 2>/dev/null || true
    launch_app TextEdit /System/Applications/TextEdit.app
    ensure_textedit
    launch_app Calculator /System/Applications/Calculator.app
    separate_windows
}

# ---- T-4 scenarios (TextEdit untitled document) ----
sample_text() { winfind TextEdit; text_point; click "$TX" "$TY"; type_text "hello world sugar plum"; nap; }
prep_click() { ensure_textedit; }
sc_click() { text_point; click "$TX" "$TY"; }
prep_double_click() { ensure_textedit; sample_text; }
sc_double_click() { winfind TextEdit; text_point; click "$TX" "$TY" "" 2; nap 0.4; click "$TX" "$TY" "" 3; }
prep_drag() { ensure_textedit; sample_text; }
sc_drag() { winfind TextEdit; text_point; drag "$((W_X + 20))" "$TY" "$((W_X + 250))" "$TY" --steps 12; }
prep_keys_modifiers() { ensure_textedit; text_point; click "$TX" "$TY"; }
sc_keys_modifiers() {
    local spec code flag
    # left and right where the keyboard has both: shift 56/60, control 59/62, option 58/61, command 55/54
    for spec in 56:shift 60:shift 59:ctrl 62:ctrl 58:alt 61:alt 55:cmd 54:cmd; do
        code=${spec%%:*}; flag=${spec##*:}
        step "key a with $flag held via key code $code"
        mod_down "$code" "$flag"
        key "$(kc a)" "$flag"
        mod_up "$code"
        nap 0.3
    done
}
prep_dead_key() { ensure_textedit; text_point; click "$TX" "$TY"; }
sc_dead_key() { key "$(kc e)" alt; nap 0.3; key "$(kc e)"; }
# layout-key: types y and z (virtual keys 16 and 6, which German swaps) with the German layout selected, to count
# UCKeyTranslate calls with key-translate.d. The probe's input-source command (TISSelectInputSource) switches the
# layout and returns the previous one, which is restored at the end and, if the run fails, by cleanup_all.
layout_key_previous=""
restore_input_source() {
    [[ -n $layout_key_previous ]] || return 0
    "$probectl" input-source --id "$layout_key_previous" >/dev/null 2>&1 || echo "scenario.sh: WARNING: could not restore input source $layout_key_previous" >&2
    layout_key_previous=""
}
prep_layout_key() {
    ensure_textedit; text_point; click "$TX" "$TY"
    step "select input source com.apple.keylayout.German"
    pc input-source --id com.apple.keylayout.German
    layout_key_previous=$(printf '%s' "$reply" | python3 -c 'import json, sys; print(json.load(sys.stdin).get("before") or "")')
    printf '%s' "$reply" | python3 -c 'import json, sys; sys.exit(json.load(sys.stdin).get("after") != "com.apple.keylayout.German")' ||
        { echo "FAIL: input source is not German after the switch: $reply" >&2; exit 1; }
    nap 1
}
sc_layout_key() { key "$(kc y)"; nap 0.3; key "$(kc z)"; nap 0.3; restore_input_source; }
prep_scroll() {
    local i
    ensure_textedit; text_point; click "$TX" "$TY"
    for i in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40; do
        type_text "line"; key "$KEY_RETURN"
    done
}
sc_scroll() {
    winfind TextEdit; text_point
    # line units (wheel) then pixel units (trackpad-like; post scroll has no phase or momentum fields)
    pc post scroll -3 --units line --x "$TX" --y "$TY"; nap 0.3
    pc post scroll 3 --units line --x "$TX" --y "$TY"; nap 0.3
    pc post scroll -60 --units pixel --x "$TX" --y "$TY"; nap 0.3
    pc post scroll 60 --units pixel --x "$TX" --y "$TY"
}
prep_menu_open() { ensure_textedit; }
# The menu title position is not hard-coded: Ctrl+F2 focuses the menu bar (Apple menu), four Right keys reach
# Format (Apple, TextEdit, File, Edit, Format), Down opens it. SCENARIO_FORMAT_X (menu bar x of the "Format" title)
# switches to a click at (x, 10) instead.
sc_menu_open() {
    local i
    if [[ -n ${SCENARIO_FORMAT_X:-} ]]; then
        click "$SCENARIO_FORMAT_X" 10
    else
        key "$KEY_F2" ctrl
        nap 0.3
        for i in 1 2 3 4; do key "$KEY_RIGHT"; done
        key "$KEY_DOWN"
    fi
    nap 1
    pc windows >/dev/null; printf '%s\n' "$reply" >"$out/menu-open-windows-open.json"
    key "$KEY_ESCAPE"; nap 0.3; key "$KEY_ESCAPE"
}
# menu-calculator: Calculator's View menu by mouse, as `just vm-test calculator` does it: open it and choose
# Scientific, open it and choose Basic, open it and close it with Escape. The titles are where Calculator draws them on a
# 1280-point desktop (View at 245, the items at y 59 and 36). Meant for `--ws-dtrace-script ws-mig.d`.
prep_menu_calculator() { cap_owner=Calculator; launch_app Calculator /System/Applications/Calculator.app; }
sc_menu_calculator() {
    local item
    calc_display; switch_click Calculator "$CX" "$CY"; nap 1
    for item in 266,59 260,36; do
        step "open View, choose the item at $item"
        click 245 12; nap 1.5
        pc windows >/dev/null; printf '%s\n' "$reply" >"$out/menu-calculator-open-${item%,*}.json"
        click "${item%,*}" "${item#*,}"; nap 1.5
    done
    step "open View, close it with Escape"
    click 245 12; nap 1.5
    key "$KEY_ESCAPE"; nap 1
    pc windows >/dev/null; printf '%s\n' "$reply" >"$out/menu-calculator-closed.json"
}
# status-items: what SystemUIServer and ControlCenter send WindowServer when they start and when their menus open. Each is
# killed (launchd starts it again), then each of its items is clicked open and closed. A stock guest shows no
# SystemUIServer items, so the run puts Eject and Time Machine in its menuExtras; the domain is restored at the end and, if
# the run fails, by cleanup_all. Positions come from the window list. Meant for `--ws-dtrace-script ws-mig.d`.
menu_extras_domain=com.apple.systemuiserver
menu_extras_saved=""   # the exported domain, while it is changed
plist_keys() { python3 -c 'import plistlib, sys; print("\n".join(plistlib.load(open(sys.argv[1], "rb"))))' "$1"; }
restore_menu_extras() {
    local saved=$menu_extras_saved keys now key
    [[ -n $saved ]] || return 0
    step "restore $menu_extras_domain and restart SystemUIServer"
    now="$out/menu-extras-now.plist"
    keys=$(plist_keys "$saved")
    if [[ -n $keys ]]; then
        gui_user_run /usr/bin/defaults import "$menu_extras_domain" "$saved" ||
            echo "scenario.sh: WARNING: could not restore $menu_extras_domain; run: defaults import $menu_extras_domain $saved" >&2
    fi
    # The import may keep keys that were not there before (menuExtras itself, or what SystemUIServer added).
    if gui_user_run /usr/bin/defaults export "$menu_extras_domain" - >"$now"; then
        while IFS= read -r key; do
            [[ -n $key ]] || continue
            if ! grep -qxF -- "$key" <<<"$keys"; then
                gui_user_run /usr/bin/defaults delete "$menu_extras_domain" "$key" ||
                    echo "scenario.sh: WARNING: could not delete $menu_extras_domain '$key'" >&2
            fi
        done <<<"$(plist_keys "$now")"
    fi
    gui_user_run /usr/bin/killall SystemUIServer || echo "scenario.sh: WARNING: could not restart SystemUIServer" >&2
    if ! gui_user_run /usr/bin/defaults export "$menu_extras_domain" - >"$now" ||
        ! python3 -c 'import plistlib, sys; a, b = (plistlib.load(open(p, "rb")).get("menuExtras") for p in sys.argv[1:]); sys.exit(a != b)' "$saved" "$now"; then
        echo "scenario.sh: WARNING: menuExtras of $menu_extras_domain is not what it was; the saved domain is $saved" >&2
    fi
    menu_extras_saved=""
}
prep_status_items() {
    local extras="/System/Library/CoreServices/Menu Extras" saved="$out/menu-extras-saved.plist"
    ensure_textedit
    step "add Eject and Time Machine to SystemUIServer's menuExtras"
    if ! gui_user_run /usr/bin/defaults export "$menu_extras_domain" - >"$saved" || ! plist_keys "$saved" >/dev/null; then
        echo "FAIL: could not save $menu_extras_domain" >&2
        exit 1
    fi
    menu_extras_saved=$saved
    gui_user_run /usr/bin/defaults write "$menu_extras_domain" menuExtras -array "$extras/Eject.menu" "$extras/TimeMachine.menu"
}
# status_windows PID [NAME...]: "wid x y w h name" of the on-screen layer-25 windows of PID in the last window list, right
# to left; with NAMEs only the windows with those names.
status_windows() {
    printf '%s' "$reply" | python3 -c '
import json, sys
pid, names = int(sys.argv[1]), sys.argv[2:]
ws = [w for w in json.load(sys.stdin).get("windows", []) if w.get("owner_pid") == pid and w.get("layer") == 25 and w.get("onscreen") and (w.get("bounds") or {}).get("Width")]
for w in sorted(ws, key=lambda w: -w["bounds"]["X"]):
    b = w["bounds"]
    if not names or w.get("name") in names:
        print("%d %d %d %d %d %s" % (w["number"], b["X"], b["Y"], b["Width"], b["Height"], w.get("name") or "-"))
' "$@"
}
# restart_status_owner PROCESS: kills it, waits up to 40 s until its successor shows status items and saves the window list 2 s later.
restart_status_owner() {
    local name=$1 file old pid="" deadline
    file="$out/status-items-$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]').json"
    step "restart $name"
    old=$(pgrep -n -x "$name") || { echo "FAIL: $name is not running" >&2; exit 1; }
    note "restart-$name" "killall $name (pid $old)"
    gui_user_run /usr/bin/killall "$name"
    deadline=$((SECONDS + 40))
    while :; do
        pid=$(pgrep -n -x "$name") || pid=""
        if [[ -n $pid && $pid != "$old" ]]; then
            pc windows --all --detail >/dev/null
            [[ -z $(status_windows "$pid") ]] || break
        fi
        if ((SECONDS >= deadline)); then
            echo "FAIL: $name (pid ${pid:-none}, before $old) shows no status items 40 s after killall" >&2
            exit 1
        fi
        sleep 0.5
    done
    note "items-$name" "pid $pid"
    sleep 2
    pc windows --all --detail; printf '%s\n' "$reply" >"$file"
    status_windows "$pid" | sed "s/^/  $name item: /"
}
status_n=0
# click_status_items PROCESS [NAME...]: opens and closes each item, right to left. A NAME without a window is only noted.
click_status_items() {
    local name=$1 pid list line want wid x y w h title
    local items=()
    shift
    pid=$(pgrep -n -x "$name") || { echo "FAIL: $name is not running" >&2; exit 1; }
    pc windows --all --detail >/dev/null
    list=$(status_windows "$pid" "$@")
    for want in "$@"; do
        grep -q " $want\$" <<<"$list" || echo "  note: $name shows no $want item"
    done
    while IFS= read -r line; do [[ -z $line ]] || items+=("$line"); done <<<"$list"
    for line in ${items[@]+"${items[@]}"}; do
        read -r wid x y w h title <<<"$line"
        status_n=$((status_n + 1))
        x=$((x + w / 2)) y=$((y + h / 2))
        step "item $status_n: $name '$title' (window $wid), click at $x,$y"
        note "open-$status_n" "$name '$title' window $wid at $x,$y"
        click "$x" "$y"; sleep 1
        pc windows --all --detail; printf '%s\n' "$reply" >"$out/status-items-open-$status_n.json"
        note "close-$status_n" "$name '$title'"
        click "$x" "$y"; sleep 1
        pc windows --all --detail; printf '%s\n' "$reply" >"$out/status-items-closed-$status_n.json"
    done
}
sc_status_items() {
    status_n=0
    restart_status_owner SystemUIServer
    restart_status_owner ControlCenter
    click_status_items SystemUIServer
    click_status_items ControlCenter BentoBox WiFi
    note restore "menuExtras"
    restore_menu_extras
}
prep_sheet() { cap_owner=SugarplumProbe; }
sc_sheet() {
    pc test close
    pc test window; nap
    pc test sheet; nap 1
    winfind SugarplumProbe && pc capture "$W_ID" "$out/sheet-open.png"
    pc test close
}
prep_modal() { cap_owner=SugarplumProbe; }
sc_modal() {
    pc test window; nap
    pc test modal --modal-seconds 6 &   # replies while tracking; runs in the background so the next steps can follow
    local bg=$!
    nap 1.5
    winfind SugarplumProbe && pc capture "$W_ID" "$out/modal-open.png"
    key "$KEY_RETURN"
    wait "$bg" || true
    nap
    pc test close
}

# ---- activation scenarios (audit A-3, A-4, A-5) ----
# Each step calls `note` right before the action and `snap` after it, so <scenario>-steps.log lines can be lined
# up with ws-dtrace.txt by wall-clock milliseconds.
probe_pid() { pgrep -n -x SugarplumProbe; }
probe_activate() { pc test activate --settle 0.6; }
wait_running() {   # wait_running NAME [SECONDS]: up to SECONDS (default 10) for the process
    local i
    for ((i = 0; i < ${2:-10} * 2; i++)); do pgrep -x "$1" >/dev/null && return 0; sleep 0.5; done
    echo "FAIL: $1 did not start" >&2; exit 1
}
quit_app() {   # quit_app NAME: AppleScript quit in the GUI session, up to 5 s, then pkill
    local i
    pgrep -x "$1" >/dev/null || return 0
    gui_user_run /usr/bin/osascript -e "quit app \"$1\"" >/dev/null 2>&1 || true
    for i in 1 2 3 4 5 6 7 8 9 10; do pgrep -x "$1" >/dev/null || return 0; sleep 0.5; done
    echo "  warning: $1 ignored the quit request, pkill"
    pkill -x "$1" || true
    sleep 1
}
# dock_tile TITLE: sets DX DY to the centre of the Dock item with that title; fails when there is none.
dock_tile() {
    local line
    pc dock-items
    line=$(printf '%s' "$reply" | python3 -c '
import json, sys
for it in json.load(sys.stdin).get("items", []):
    f = it.get("frame")
    if it.get("title") == sys.argv[1] and f:
        print("%d %d" % (f["x"] + f["w"] / 2, f["y"] + f["h"] / 2))
        break
' "$1")
    [[ -n $line ]] || { echo "FAIL: no Dock item titled '$1' (see the dock-items reply above)" >&2; exit 1; }
    read -r DX DY <<<"$line"
}
# wininfo WID: sets WB_X WB_Y WB_W WB_H from `windows --all`; returns 1 when the window is not listed.
wininfo() {
    local line
    pc windows --all
    line=$(printf '%s' "$reply" | python3 -c '
import json, sys
for w in json.load(sys.stdin).get("windows", []):
    if w.get("number") == int(sys.argv[1]) and w.get("bounds"):
        b = w["bounds"]
        print("%d %d %d %d" % (b["X"], b["Y"], b["Width"], b["Height"]))
        break
' "$1")
    [[ -n $line ]] || return 1
    read -r WB_X WB_Y WB_W WB_H <<<"$line"
}
# probe_wids: comma-separated numbers of all SugarplumProbe windows (windows --all).
probe_wids() {
    pc windows --all >/dev/null   # callers capture stdout; keep pc's "ok:" line out of it
    printf '%s' "$reply" | python3 -c '
import json, sys
print(",".join(str(w["number"]) for w in json.load(sys.stdin).get("windows", []) if w.get("owner_name") == "SugarplumProbe"))
'
}
# new_probe_window KNOWN_CSV: sets NW_ID NW_X NW_Y NW_W NW_H to the on-screen probe window not in KNOWN with the
# highest SkyLight level (the file windows --all --detail is also left in <out>/$cur_scenario-last-windows.json).
new_probe_window() {
    local line
    pc windows --all --detail
    printf '%s\n' "$reply" >"$out/$cur_scenario-last-windows.json"
    line=$(printf '%s' "$reply" | python3 -c '
import json, sys
known = set(int(n) for n in sys.argv[1].split(",") if n)
best = None
for w in json.load(sys.stdin).get("windows", []):
    b = w.get("bounds") or {}
    if w.get("owner_name") != "SugarplumProbe" or w["number"] in known or not w.get("onscreen") or not b.get("Width"):
        continue
    key = w.get("level") if isinstance(w.get("level"), int) else w.get("layer", 0)
    if best is None or key > best[0]:
        best = (key, w["number"], b["X"], b["Y"], b["Width"], b["Height"])
if best:
    print("%d %d %d %d %d" % best[1:])
' "$1")
    [[ -n $line ]] || return 1
    read -r NW_ID NW_X NW_Y NW_W NW_H <<<"$line"
}
# front_textedit: activate TextEdit and fail unless it is the frontmost app.
front_textedit() {
    local tpid
    tpid=$(pgrep -n -x TextEdit) || { echo "FAIL: TextEdit is not running" >&2; exit 1; }
    pc activate-app --pid "$tpid"
    [[ $(rjson 'd.get("frontmost_pid")') == "$tpid" ]] || { echo "FAIL: TextEdit pid $tpid is not frontmost" >&2; exit 1; }
    nap 0.5
}

prep_activation_launch() { cap_owner=Calculator; }
sc_activation_launch() {
    local cpid
    step "1. open -a TextEdit with TextEdit quit and the probe active"
    quit_app TextEdit
    probe_activate
    note open-launch-start "open -a TextEdit"
    gui_user_run /usr/bin/open -a TextEdit
    wait_running TextEdit
    sleep 3
    snap open-launch "open -a TextEdit"

    step "2. launch Calculator from its Dock tile"
    quit_app Calculator
    probe_activate
    dock_tile Calculator
    note dock-launch-start "click Dock tile Calculator at $DX,$DY"
    click "$DX" "$DY"
    wait_running Calculator
    sleep 3
    snap dock-launch "Dock tile at $DX,$DY"

    step "3. click the Dock tile of the running Calculator"
    probe_activate
    dock_tile Calculator
    note dock-reactivate-start "click Dock tile Calculator at $DX,$DY"
    click "$DX" "$DY"
    sleep 1.5
    snap dock-reactivate "Dock tile at $DX,$DY"

    step "4. TextEdit active, the probe activates itself"
    pc activate-app --bundle-id com.apple.TextEdit
    nap 1
    note self-activate-start "test activate (activateIgnoringOtherApps)"
    pc test activate --settle 1
    snap self-activate "probe activates itself"

    step "5. the probe activates Calculator"
    probe_activate
    cpid=$(pgrep -n -x Calculator) || { echo "FAIL: Calculator is not running" >&2; exit 1; }
    note activate-other-start "activate-app --pid $cpid"
    pc activate-app --pid "$cpid"
    sleep 1
    snap activate-other "activate-app --pid $cpid"

    step "6. Cmd-Tab from Calculator"
    pc activate-app --pid "$cpid"
    nap 1
    note cmd-tab-start "keys 55 down, 48 cmd, 55 up"
    mod_down 55 cmd
    key 48 cmd
    mod_up 55
    sleep 1.5
    snap cmd-tab "Cmd-Tab"
}

# Layout (1280x800 points, menu bar 24, Dock ~70): TextEdit is moved to the left, probe windows sit at x >= 700:
#   Normal 700,50 250x180 | Floating 990,50 270x160 | Nonactivating 700,290 270x160 | Tooltip 960,290 300x170
#   popup menu at 700,520; the status item is in the menu bar.
prep_activation_clicks() {
    local tx
    cap_owner=SugarplumProbe
    pc test close
    ensure_textedit
    if ((W_X + W_W > 690)); then
        step "move TextEdit to the left half"
        drag $((W_X + W_W / 2)) $((W_Y + 8)) $((20 + W_W / 2)) $((60 + 8))
        nap 1
        winfind TextEdit
    fi
    if ((W_X + W_W > 690)); then
        echo "FAIL: TextEdit ($W_X,$W_Y ${W_W}x$W_H) overlaps the probe windows at x>=700" >&2; exit 1
    fi
    step "probe windows"
    pc test window --title "Probe Normal" --x 700 --y 50 --w 250 --h 180
    N_WIN=$(rjson 'd["window_number"]')
    pc test panel --title "Probe Floating" --x 990 --y 50 --w 270 --h 160 --floating
    P_FLOAT=$(rjson 'd["panel_window_number"]')
    pc test panel --title "Probe Nonactivating" --x 700 --y 290 --w 270 --h 160 --floating --nonactivating
    P_NONACT=$(rjson 'd["panel_window_number"]')
    pc test tooltip --title "Probe Tooltip" --x 960 --y 290 --w 300 --h 170
    T_WIN=$(rjson 'd["window_number"]')
    T_X=$(rjson 'int(d["tooltip_target"]["x"])'); T_Y=$(rjson 'int(d["tooltip_target"]["y"])')
    pc test status_item
    S_X=$(rjson 'int(d["status_frame"]["x"] + d["status_frame"]["w"] / 2)')
    S_Y=$(rjson 'int(d["status_frame"]["y"] + d["status_frame"]["h"] / 2)')
    echo "  normal=$N_WIN floating=$P_FLOAT nonactivating=$P_NONACT tooltip=$T_WIN target=$T_X,$T_Y status=$S_X,$S_Y"
    pc windows --all --detail; printf '%s\n' "$reply" >"$out/activation-clicks-windows-setup.json"
    KNOWN=$(probe_wids)
    echo "  known probe windows: $KNOWN"
    # the geometry check from the README: nothing may overlap TextEdit
    winfind TextEdit
    tx=$((W_X + W_W))
    wininfo "$N_WIN" && echo "  normal at $WB_X,$WB_Y ${WB_W}x$WB_H (TextEdit right edge $tx)"
}
click_center_of() {   # click_center_of WID [flags]: centre of the window's bounds
    wininfo "$1" || { echo "FAIL: window $1 is not listed" >&2; exit 1; }
    click $((WB_X + WB_W / 2)) $((WB_Y + WB_H / 2)) "${2:-}"
}
sc_activation_clicks() {
    local target tbar
    for target in normal normal-cmd normal-right normal-other floating nonactivating status-item tooltip popup-menu modal sheet; do
        step "target $target"
        front_textedit
        snap "before-$target"
        case "$target" in
        normal) note "click-$target" "left click"; click_center_of "$N_WIN" ;;
        normal-cmd) note "click-$target" "cmd+click"; click_center_of "$N_WIN" cmd ;;
        normal-right)
            note "click-$target" "right click"
            wininfo "$N_WIN"; pc post click $((WB_X + WB_W / 2)) $((WB_Y + WB_H / 2)) --button right
            nap 0.3; key "$KEY_ESCAPE" ;;
        normal-other)
            note "click-$target" "other (middle) click"
            wininfo "$N_WIN"; pc post click $((WB_X + WB_W / 2)) $((WB_Y + WB_H / 2)) --button other ;;
        floating) note "click-$target" "left click"; click_center_of "$P_FLOAT" ;;
        nonactivating)
            # the text field: content x 20..260, y from the bottom 100..124 of a 160-high content area
            wininfo "$P_NONACT"; tbar=$((WB_H - 160))
            note "click-$target" "left click in the text field"
            click $((WB_X + 140)) $((WB_Y + tbar + 48)) ;;
        status-item) note "click-$target" "left click at $S_X,$S_Y"; click "$S_X" "$S_Y" ;;
        tooltip)
            note "hover-$target" "move to $T_X,$T_Y, wait 2.5 s"
            pc post move "$T_X" "$T_Y"
            sleep 2.5
            if new_probe_window "$KNOWN"; then
                cp "$out/$cur_scenario-last-windows.json" "$out/activation-clicks-tooltip-windows.json"
                note "click-$target" "tooltip window $NW_ID at $NW_X,$NW_Y ${NW_W}x$NW_H"
                click $((NW_X + NW_W / 2)) $((NW_Y + NW_H / 2))
            else
                cp "$out/$cur_scenario-last-windows.json" "$out/activation-clicks-tooltip-windows.json"
                note "click-$target" "tooltip-window=none"
            fi ;;
        popup-menu)
            pc test popup_menu --no-activate --x 700 --y 520 --menu-seconds 6
            nap 0.8
            if new_probe_window "$KNOWN"; then
                cp "$out/$cur_scenario-last-windows.json" "$out/activation-clicks-popup-menu-windows.json"
                note "click-$target" "menu window $NW_ID at $NW_X,$NW_Y ${NW_W}x$NW_H, second item"
                # three items: the second one is in the middle (a third of the height is the first item's lower edge)
                click $((NW_X + 40)) $((NW_Y + NW_H / 2))
            else
                note "click-$target" "popup-menu-window=none"
            fi ;;
        modal)
            "$probectl" test modal --modal-seconds 12 >"$out/activation-clicks-modal-reply.json" 2>&1 &
            local bg=$!
            nap 1
            pc activate-app --bundle-id com.apple.TextEdit
            nap 0.5
            snap "modal-textedit-active"
            if new_probe_window "$KNOWN"; then
                note "click-$target" "modal window $NW_ID at $NW_X,$NW_Y ${NW_W}x$NW_H"
                click $((NW_X + NW_W / 2)) $((NW_Y + NW_H / 2))
            else
                note "click-$target" "modal-window=none"
            fi
            nap 0.5
            snap "after-$target-click"
            key "$KEY_RETURN"
            wait "$bg" || true ;;
        sheet)
            pc test sheet
            nap 1
            pc activate-app --bundle-id com.apple.TextEdit
            nap 0.5
            snap "sheet-textedit-active"
            if new_probe_window "$KNOWN"; then
                note "click-$target" "sheet window $NW_ID at $NW_X,$NW_Y ${NW_W}x$NW_H"
                click $((NW_X + NW_W / 2)) $((NW_Y + NW_H / 2))
            else
                note "click-$target" "sheet-window=none"
            fi
            nap 0.5
            snap "after-$target-click"
            key "$KEY_RETURN" ;;
        esac
        nap 1
        snap "after-$target"
    done
    pc test close
}

prep_close_key() { cap_owner=TextEdit; pc test close; }
sc_close_key() {
    local n panel
    step "probe: floating panel, window A, window B (B key)"
    pc test panel --title "Close Panel" --x 1000 --y 60 --w 250 --h 160 --floating
    pc test window --title "Close A" --x 700 --y 60 --w 280 --h 200
    pc test window --title "Close B" --x 700 --y 300 --w 280 --h 200
    nap 0.5
    snap probe-before-close
    note close-key-start "test close_key"
    pc test close_key
    snap probe-after-close
    pc test close
    step "TextEdit: two documents, Cmd+W the front one"
    ensure_textedit
    key "$(kc n)" cmd
    nap 1
    snap textedit-two-windows
    note cmd-w-start "Cmd+W"
    key "$(kc w)" cmd
    nap 1
    read -r n panel <<<"$(count_windows TextEdit)"
    if [[ $n -ge 2 ]]; then
        step "save sheet showing: Cmd+Delete (Delete)"
        key "$KEY_DELETE" cmd
        nap 1
    fi
    snap textedit-after-close
}

# ---- ordering scenarios (audit O-1 to O-5) ----
# ord_snap NAME [details]: settle SETTLE seconds (default 1.5), snap, and save the full window list as
# <out>/<scenario>-<nn>-NAME-windows.json (nn counts the steps of the scenario).
ord_n=0
ord_snap() {
    local name=$1 settle=${ORD_SETTLE:-1.5}
    shift
    sleep "$settle"
    ord_n=$((ord_n + 1))
    snap "$name" "$@"
    pc windows --all --detail
    printf '%s\n' "$reply" >"$out/$cur_scenario-$(printf '%02d' "$ord_n")-$name-windows.json"
}
# ord_reply NAME: saves the last probectl reply (the raw SkyLight commands carry the window stacks) under the number of the
# next ord_snap.
ord_reply() { printf '%s\n' "$reply" >"$out/$cur_scenario-$(printf '%02d' $((ord_n + 1)))-$1-reply.json"; }
# te_windows: "number x y w h" of the on-screen layer-0 TextEdit windows, oldest (lowest number) first.
te_windows() {
    pc windows --all >/dev/null
    printf '%s' "$reply" | python3 -c '
import json, sys
ws = [w for w in json.load(sys.stdin).get("windows", []) if w.get("owner_name") == "TextEdit" and w.get("layer") == 0 and w.get("onscreen") and (w.get("bounds") or {}).get("Width", 0) > 100]
for w in sorted(ws, key=lambda w: w["number"]):
    b = w["bounds"]
    print("%d %d %d %d %d" % (w["number"], b["X"], b["Y"], b["Width"], b["Height"]))
'
}

prep_ordering_textedit() {
    cap_owner=TextEdit
    ord_n=0
    step "open -a TextEdit (an untitled document opens after the reset)"
    note launch "open -a TextEdit"
    gui_user_run /usr/bin/open -a TextEdit
    wait_running TextEdit
    sleep 2
}
sc_ordering_textedit() {
    local n panel old minx miny dx dy line
    ord_snap launch "TextEdit after open -a"
    step "new-window: Cmd+N"
    pc activate-app --bundle-id com.apple.TextEdit; nap 0.5
    note new-window-start "Cmd+N"
    key "$(kc n)" cmd
    ord_snap new-window "Cmd+N"

    step "click-other-window: title bar of the older window"
    read -r old minx miny dx dy <<<"$(te_windows | head -n 1)"
    echo "  older window $old at ($minx,$miny) ${dx}x$dy"
    note click-other-window-start "click title bar of window $old"
    click "$((minx + dx / 2))" "$((miny + 10))"
    ord_snap click-other-window "title bar click on window $old"

    step "close-window: Cmd+W on the front (unedited) window"
    note close-window-start "Cmd+W"
    key "$(kc w)" cmd
    ord_snap close-window "Cmd+W"

    step "minimize: Cmd+M"
    note minimize-start "Cmd+M"
    key "$(kc m)" cmd
    sleep 1   # the genie animation
    ord_snap minimize "Cmd+M"

    step "restore: click the minimized window's Dock item"
    pc dock-items
    line=$(printf '%s' "$reply" | python3 -c '
import json, sys
for it in json.load(sys.stdin).get("items", []):
    f = it.get("frame")
    if it.get("subrole") == "AXMinimizedWindowDockItem" and f:
        print("%d %d" % (f["x"] + f["w"] / 2, f["y"] + f["h"] / 2))
        break
')
    if [[ -n $line ]]; then
        read -r DX DY <<<"$line"
        note restore-start "click minimized Dock item at $DX,$DY"
        click "$DX" "$DY"
    else
        echo "  no AXMinimizedWindowDockItem in the Dock: falling back to AppleScript (miniaturized false)"
        note restore-start "fallback: no minimized Dock item, osascript miniaturized=false (may need Automation permission)"
        gui_user_run /usr/bin/osascript -e 'tell application "TextEdit" to set miniaturized of every window to false' >/dev/null 2>&1 ||
            echo "  warning: the osascript fallback failed; the window may stay minimized" >&2
    fi
    sleep 1
    ord_snap restore "restore from the Dock"

    step "type-and-close: type, Cmd+W (save sheet), Cmd+Delete"
    pc activate-app --bundle-id com.apple.TextEdit; nap 0.5
    winfind TextEdit && { text_point; click "$TX" "$TY"; }
    type_text ordering
    note type-and-close-start "Cmd+W with edited text"
    key "$(kc w)" cmd
    ord_snap type-and-close-sheet "save sheet open"
    key "$KEY_DELETE" cmd
    ord_snap type-and-close "after Cmd+Delete (Delete)"

    step "open-panel: Cmd+O"
    read -r n panel <<<"$(count_windows TextEdit)"
    if [[ $n -eq 0 ]]; then
        note open-panel-new "Cmd+N first (no document left)"
        key "$(kc n)" cmd
        nap 1
    fi
    note open-panel-start "Cmd+O"
    key "$(kc o)" cmd
    ord_snap open-panel "open panel showing"
    key "$KEY_ESCAPE"
    ord_snap open-panel-closed "Escape"

    step "font-panel: Cmd+T"
    note font-panel-start "Cmd+T"
    key "$(kc t)" cmd
    ord_snap font-panel "Fonts panel showing"
    key "$(kc t)" cmd
    ord_snap font-panel-closed "Cmd+T again"

    step "switch-app: Calculator, then TextEdit again"
    gui_user_run /usr/bin/open -a Calculator
    wait_running Calculator
    sleep 2
    note switch-app-calculator "activate-app Calculator"
    pc activate-app --bundle-id com.apple.calculator
    ord_snap switch-calculator "Calculator activated"
    note switch-app-textedit "activate-app TextEdit"
    pc activate-app --bundle-id com.apple.TextEdit
    ord_snap switch-textedit "TextEdit activated again"
}

prep_ordering_finder() {
    cap_owner=Finder
    ord_n=0
    local uid=$gui_uid
    if [[ $trace_launched -eq 1 ]]; then
        step "restart Finder under the tracer (dir $out/trace-launched)"
        mkdir -p "$out/trace-launched"; chmod 0777 "$out/trace-launched"
        local args=(--launchd com.apple.Finder --trace-dir "$out/trace-launched" --settle 3 --backtrace "${SUGARPLUM_HARNESS_TRACE_BACKTRACE:-0}")
        [[ -z ${SUGARPLUM_HARNESS_TRACE_FILTER:-} ]] || args+=(--filter "$SUGARPLUM_HARNESS_TRACE_FILTER")
        "$here/launch.sh" "${args[@]}" >/dev/null 2>"$out/launch-finder.log" ||
            { echo "FAIL: Finder under the tracer" >&2; cat "$out/launch-finder.log" >&2; exit 1; }
        launchd_env_set on   # launch.sh --launchd unset the variables it set
    else
        step "restart Finder (launchctl kickstart -k)"
        as_root launchctl kickstart -k "gui/$uid/com.apple.Finder" </dev/null
        sleep 3
    fi
    wait_running Finder
}
sc_ordering_finder() {
    ord_snap launch "Finder after the restart: does it show a window?"
    step "Cmd+N in Finder"
    pc activate-app --bundle-id com.apple.finder; nap 0.8
    note new-window-start "Cmd+N"
    key "$(kc n)" cmd
    ord_snap new-window "Cmd+N"
    step "Cmd+W in Finder"
    note close-window-start "Cmd+W"
    key "$(kc w)" cmd
    ord_snap close-window "Cmd+W"
}

# ordering-raw helpers. RW_A/B/C are the raw windows (A bottom, C top in the baseline A<B<C).
raw_new() {   # raw_new NAME X Y [extra raw-window options]: sets the variable RW_NAME to the wid
    local name=$1 x=$2 y=$3
    shift 3
    pc raw-window --x "$x" --y "$y" --w 300 --h 200 "$@"
    printf -v "RW_$name" '%s' "$(rjson 'd["wid"]')"
    ord_reply "raw-$name"
}
raw_baseline() {   # A < B < C (C in front), one sls_order_list call
    pc sls-order-list --wids "$RW_A,$RW_B,$RW_C" --ops 1,1,1 --rels 0,0,0
}
prep_ordering_raw() {
    cap_owner=SugarplumProbe
    ord_n=0
    pc test close
    probe_activate
}
sc_ordering_raw() {
    local mode t
    step "1. O-2: a flushed, never-ordered raw window"
    raw_new F 700 100 --order none
    ord_snap flushed-never-ordered "raw window $RW_F flushed, SLSOrderWindow not called"
    note order-front-start "SLSOrderWindow $RW_F mode 1 rel 0"
    pc sls-order "$RW_F" 1 0; ord_reply order-front
    ord_snap order-front "SLSOrderWindow mode 1 rel 0"
    pc raw-close
    sleep 0.5

    step "2. O-4: three overlapping windows, every order mode for A"
    raw_new A 100 120 --order front; ord_snap created-A
    raw_new B 160 180 --order front; ord_snap created-B
    raw_new C 220 240 --order front; ord_snap created-C
    for mode in 1 -1 0 2 3 -2; do
        raw_baseline
        sleep 0.5
        note order-mode-start "A mode $mode rel 0"
        pc sls-order "$RW_A" "$mode" 0; ord_reply "A-mode-$mode-rel0"
        ord_snap "A-mode-$mode-rel0" "SLSOrderWindow A mode $mode rel 0"
    done
    for mode in 1 -1 2; do
        raw_baseline
        sleep 0.5
        note order-mode-start "A mode $mode rel B"
        pc sls-order "$RW_A" "$mode" "$RW_B"; ord_reply "A-mode-$mode-relB"
        ord_snap "A-mode-$mode-relB" "SLSOrderWindow A mode $mode rel B"
    done

    step "3. O-4: SLSOrderWindowList"
    raw_baseline; sleep 0.5
    note list-swap-start "list: A above C, C below A (one call)"
    pc sls-order-list --wids "$RW_A,$RW_C" --ops 1,-1 --rels "$RW_C,$RW_A"; ord_reply list-swap
    ord_snap list-swap "two entries: A above C, C below A"
    raw_baseline; sleep 0.5
    note list-op2-start "list: op 2 for A"
    pc sls-order-list --wids "$RW_A" --ops 2 --rels 0; ord_reply list-op2
    ord_snap list-op2 "one entry, op 2 (front)"
    raw_baseline; sleep 0.5
    note list-op2-two-start "list: op 2 for A and for B"
    pc sls-order-list --wids "$RW_A,$RW_B" --ops 2,2 --rels 0,0; ord_reply list-op2-two
    ord_snap list-op2-two "two entries, both op 2"

    step "4. O-1, O-3: transactions (gap 400 ms between the operations)"
    raw_baseline; sleep 0.5
    note txn-order-async-start "txn: order A front, async commit"
    pc sls-transaction --gap-ms 400 --ops "[{\"op\":\"order\",\"wid\":$RW_A,\"mode\":1,\"rel\":0}]"; ord_reply txn-order-async
    ord_snap txn-order-async "transaction: order A front, async"
    raw_baseline; sleep 0.5
    note txn-out-front-sync-start "txn: order A out, order B front, sync commit"
    pc sls-transaction --sync --gap-ms 400 --ops "[{\"op\":\"order\",\"wid\":$RW_A,\"mode\":0,\"rel\":0},{\"op\":\"order\",\"wid\":$RW_B,\"mode\":1,\"rel\":0}]"; ord_reply txn-out-front-sync
    ord_snap txn-out-front-sync "transaction: A out, B front, sync"
    raw_baseline; sleep 0.5
    raw_baseline; sleep 0.5
    note txn-level-front-start "txn: A level 3, order A front, async"
    pc sls-transaction --gap-ms 400 --ops "[{\"op\":\"level\",\"wid\":$RW_A,\"level\":3},{\"op\":\"order\",\"wid\":$RW_A,\"mode\":1,\"rel\":0}]"; ord_reply txn-level-front
    ord_snap txn-level-front "transaction: A level 3 then front"
    pc sls-transaction --gap-ms 100 --ops "[{\"op\":\"level\",\"wid\":$RW_A,\"level\":0}]" >/dev/null   # level back to 0

    step "5. O-5: SLSOrderFrontConditionally, probe active, A behind B"
    for t in zero now last_event stale future; do
        raw_baseline; pc sls-order "$RW_A" -1 "$RW_B" >/dev/null; sleep 0.5   # A directly below B, both below C
        probe_activate
        key "$KEY_ESCAPE"   # a key event for the probe, so last_event and stale have a timestamp
        note ofc-active-start "probe active, A t=$t"
        pc sls-order-front-conditionally "$RW_A" "$t"; ord_reply "ofc-active-$t"
        ORD_SETTLE=1 ord_snap "ofc-active-$t" "probe active, SLSOrderFrontConditionally A t=$t"
    done
    step "5b. same, TextEdit active (probe inactive)"
    ensure_textedit
    for t in zero now; do
        raw_baseline; pc sls-order "$RW_A" -1 "$RW_B" >/dev/null; sleep 0.5
        pc activate-app --bundle-id com.apple.TextEdit; nap 1
        note ofc-inactive-start "TextEdit active, A t=$t"
        pc sls-order-front-conditionally "$RW_A" "$t"; ord_reply "ofc-inactive-$t"
        ORD_SETTLE=1 ord_snap "ofc-inactive-$t" "TextEdit active, SLSOrderFrontConditionally A t=$t"
    done
    step "5c. a fresh desktop click between the probe's last event and a last_event call"
    probe_activate
    key "$KEY_ESCAPE"   # the probe's last event
    raw_baseline; pc sls-order "$RW_A" -1 "$RW_B" >/dev/null; sleep 0.5
    click 1230 400   # empty desktop, clear of the Dock and the raw windows (a fresh event for Finder, none for the probe)
    nap 1
    note ofc-after-desktop-click-start "A t=last_event after a desktop click"
    pc sls-order-front-conditionally "$RW_A" last_event; ord_reply ofc-after-desktop-click
    ORD_SETTLE=1 ord_snap ofc-after-desktop-click "last_event of the probe, a desktop click since"

    pc raw-close
}

# ---- --ws-dtrace: ws-activation.d on WindowServer ----
ws_dtrace_bg=""
ws_dtrace_check() {   # warn when dtrace has exited
    [[ -n $ws_dtrace_bg ]] || return 0
    if ! kill -0 "$ws_dtrace_bg" 2>/dev/null; then
        echo "scenario.sh: WARNING: dtrace exited early, see $out/ws-dtrace.err" >&2
        tail -n 5 "$out/ws-dtrace.err" >&2 || true
        ws_dtrace_bg=""
        return 1
    fi
}
start_ws_dtrace() {
    local ws i
    [[ -f "$here/$ws_dtrace_script" ]] || { echo "FAIL: $here/$ws_dtrace_script missing (run deploy.sh)" >&2; exit 1; }
    ws=$(pgrep -x WindowServer | head -n 1) || true
    [[ -n $ws ]] || { echo "FAIL: WindowServer is not running" >&2; exit 1; }
    step "dtrace $ws_dtrace_script on WindowServer pid $ws"
    sed -e "s/pid\$target/pid$ws/g" "$here/$ws_dtrace_script" >"$out/ws.d"
    as_root dtrace -q -x bufsize=16m -s "$out/ws.d" -o "$out/ws-dtrace.txt" 2>"$out/ws-dtrace.err" </dev/null &
    ws_dtrace_bg=$!
    for i in $(seq 1 40); do
        grep -q begin "$out/ws-dtrace.txt" 2>/dev/null && break
        ws_dtrace_check || break
        sleep 1
    done
    grep -q begin "$out/ws-dtrace.txt" 2>/dev/null || echo "scenario.sh: WARNING: no dtrace begin line in $out/ws-dtrace.txt" >&2
}
stop_ws_dtrace() {
    [[ -n $ws_dtrace_bg ]] || return 0
    ws_dtrace_check || true
    step "stop dtrace"
    # SIGTERM, not SIGINT: bash starts background jobs with SIGINT ignored, and dtrace keeps it ignored.
    as_root pkill -TERM -f "$out/ws.d" 2>/dev/null || true
    wait "$ws_dtrace_bg" 2>/dev/null || true
    ws_dtrace_bg=""
}

# ---- --client-dtrace APPNAME: client-transactions.d (or --client-dtrace-script) on an app process ----
client_dtrace_bg=""
client_dtrace_pid=""
stop_client_dtrace() {
    [[ -n $client_dtrace_bg ]] || return 0
    step "stop client dtrace ($client_dtrace_app pid $client_dtrace_pid)"
    # SIGTERM, not SIGINT: bash starts background jobs with SIGINT ignored, and dtrace keeps it ignored.
    as_root pkill -TERM -f "$out/client-$client_dtrace_app.d" 2>/dev/null || true
    wait "$client_dtrace_bg" 2>/dev/null || true
    client_dtrace_bg=""
    client_dtrace_pid=""
}
# start_client_dtrace: attaches to the newest process named APPNAME (after the scenario's prep launched it, or after
# the reset when it already runs). Does nothing when already attached to that pid; a new pid restarts it (output appended).
start_client_dtrace() {
    local pid i file="$out/client-dtrace-$client_dtrace_app.txt"
    [[ -n $client_dtrace_app ]] || return 0
    pid=$(pgrep -n -x "$client_dtrace_app") || { echo "  client dtrace: $client_dtrace_app is not running, not attached" >&2; return 1; }
    if [[ -n $client_dtrace_bg ]]; then
        if kill -0 "$client_dtrace_bg" 2>/dev/null && [[ $client_dtrace_pid == "$pid" ]]; then return 0; fi
        stop_client_dtrace
    fi
    [[ -f "$here/$client_dtrace_script" ]] || { echo "FAIL: $here/$client_dtrace_script missing (run deploy.sh)" >&2; exit 1; }
    step "dtrace $client_dtrace_script on $client_dtrace_app pid $pid"
    sed -e "s/pid\$target/pid$pid/g" "$here/$client_dtrace_script" >"$out/client-$client_dtrace_app.d"
    as_root dtrace -q -x bufsize=16m -s "$out/client-$client_dtrace_app.d" -o "$file" \
        2>"$out/client-dtrace-$client_dtrace_app.err" </dev/null &
    client_dtrace_bg=$!
    client_dtrace_pid=$pid
    for i in $(seq 1 40); do
        grep -q begin "$file" 2>/dev/null && return 0
        kill -0 "$client_dtrace_bg" 2>/dev/null || break
        sleep 1
    done
    echo "scenario.sh: WARNING: client dtrace not running, see $out/client-dtrace-$client_dtrace_app.err" >&2
    return 1
}

# ---- --trace-launched: tracer in the launchd user domain ----
trace_launched_on=0
start_trace_launched() {
    step "tracer in the launchd domain, dir $out/trace-launched"
    mkdir -p "$out/trace-launched"
    chmod 0777 "$out/trace-launched"
    trace_launched_on=1
    # SUGARPLUM_HARNESS_TRACE_BACKTRACE (frames) passes through to the launched apps' tracer.
    "$here/launch.sh" --launchd-env on --trace-dir "$out/trace-launched" \
        --backtrace "${SUGARPLUM_HARNESS_TRACE_BACKTRACE:-0}" 2>&1 | sed 's/^/  /'
}
stop_trace_launched() {
    local f
    [[ $trace_launched_on -eq 1 ]] || return 0
    trace_launched_on=0
    step "launchd domain tracer off"
    "$here/launch.sh" --launchd-env off >/dev/null 2>&1 || echo "scenario.sh: warning: --launchd-env off failed; run it by hand" >&2
    # sandboxed apps fall back to their container
    for f in "$HOME"/Library/Containers/*/Data/sugarplum-trace/*.jsonl; do
        [[ -f $f && $f -nt $run_start_marker ]] || continue
        cp "$f" "$out/trace-launched/" && echo "  $f"
    done
}
cleanup_all() {
    restore_input_source || true
    restore_menu_extras || true
    stop_client_dtrace || true
    stop_ws_dtrace || true
    stop_trace_launched || true
    dnd_restore || true
}

# ---- step log (activation scenarios) ----
wall_ms() { python3 -c 'import time;print(int(time.time()*1000))'; }
# note NAME [details]: "<wall ms> NAME details" in <out>/<scenario>-steps.log (call right before an action).
note() {
    local name=$1; shift
    echo "$(wall_ms) $name $*" >>"$out/$cur_scenario-steps.log"
}
# snap NAME [details]: note, then front=/owner= and one line per regular app from `apps --detail`, and the
# probe's `state` (cleared after the read) appended to <scenario>-probe-state.jsonl.
snap() {
    local name=$1 ms; shift
    ms=$(wall_ms)
    echo "$ms $name $*" >>"$out/$cur_scenario-steps.log"
    pc apps --detail
    printf '%s' "$reply" | python3 -c '
import json, sys
d = json.load(sys.stdin)
print("front=%s owner=%s" % (d.get("frontmost_pid"), d.get("menubar_owner_pid")))
for a in d.get("apps", []):
    if a.get("policy") != 0:
        continue
    f = lambda v: "none" if v is None else v
    print("%s pid=%s active=%d key=%s main=%s" % (a.get("name"), a.get("pid"), 1 if a.get("active") else 0, f(a.get("key_window")), f(a.get("main_window"))))
' >>"$out/$cur_scenario-steps.log"
    pc state --clear
    printf '%s' "$reply" | python3 -c '
import json, sys
d = json.load(sys.stdin)
d["step"] = sys.argv[1]
d["snap_ms"] = int(sys.argv[2])
print(json.dumps(d, sort_keys=True))
' "$name" "$ms" >>"$out/$cur_scenario-probe-state.jsonl"
}
# rjson EXPR: evaluates a Python expression on the last probectl reply `d` (own expressions only).
rjson() { printf '%s' "$reply" | python3 -c 'import json, sys; d = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }

# ---- reset before a scenario ----
reset_count=0
skip_next_reset=0
launchd_env_args=()
launchd_env_set() {   # launchd_env_set on|off: the tracer variables of --trace-launched (also around a reset)
    [[ $trace_launched_on -eq 1 ]] || return 0
    if [[ $1 == on ]]; then
        "$here/launch.sh" --launchd-env on --trace-dir "$out/trace-launched" >/dev/null 2>&1
    else
        "$here/launch.sh" --launchd-env off >/dev/null 2>&1
    fi || echo "scenario.sh: warning: launch.sh --launchd-env $1 failed" >&2
}
do_reset() {   # do_reset TAG
    local args=(--out "$out/reset-$1") t0
    [[ $reset_count -eq 0 ]] || args+=(--keep-traces)   # earlier scenarios' traces are copied out at the end
    args+=(${reset_keeps[@]+"${reset_keeps[@]}"})
    step "reset before $1"
    t0=$(wall_ms)
    launchd_env_set off   # the reset relaunches the probe and the Dock; they stay untraced
    local rc=0
    "$here/reset.sh" "${args[@]}" | sed 's/^/  /' || rc=${PIPESTATUS[0]}
    if [[ $rc -ne 0 ]]; then
        echo "FAIL: reset.sh before $1 exited $rc (see $out/reset-$1/reset-state.txt)" >&2
        exit "$rc"   # 3 = screen locked, passed through for remote-scenario.sh
    fi
    launchd_env_set on
    echo "$t0 $(wall_ms) reset $1" >>"$out/resets.log"
    reset_count=$((reset_count + 1))
    if [[ $trace_dock -eq 1 ]]; then
        step "restart the Dock under the tracer (dir $out/trace-dock)"
        mkdir -p "$out/trace-dock"; chmod 0777 "$out/trace-dock"
        "$here/launch.sh" --launchd com.apple.Dock.agent --trace-dir "$out/trace-dock" --settle 3 >/dev/null 2>"$out/trace-dock/launch.log" ||
            { echo "FAIL: Dock under the tracer" >&2; cat "$out/trace-dock/launch.log" >&2; exit 1; }
        launchd_env_set on   # launch.sh --launchd unset the variables it set
        echo "$(wall_ms) dock restarted under the tracer" >>"$out/resets.log"
    fi
}
maybe_reset() {
    case "$reset_mode" in
    each) do_reset "$1" ;;
    once) [[ $reset_count -gt 0 ]] || do_reset "$1" ;;
    esac
}

# The first reset comes before --trace-launched and --ws-dtrace start, so the probe and the Dock it relaunches
# are not traced unless asked (--trace-dock).
if [[ $reset_mode != none ]]; then do_reset "${scenarios[0]}"; skip_next_reset=1; fi
[[ $ws_dtrace -eq 0 ]] || start_ws_dtrace
[[ $trace_launched -eq 0 ]] || start_trace_launched
dnd_on
for s in "${scenarios[@]}"; do run_scenario "$s"; done
stop_client_dtrace || true

# ---- traces ----
if [[ ${#traced[@]} -gt 0 ]]; then
    nap 1
    for entry in "${traced[@]}"; do
        pid=${entry%%:*}; dir=${entry#*:}
        step "copy traces of pid $pid from $dir"
        found=0
        for f in "$dir"/*-"$pid".jsonl; do
            [[ -f $f ]] || continue
            cp "$f" "$out/trace/"
            echo "  $f"
            found=1
        done
        [[ $found -eq 1 ]] || echo "  no trace file for pid $pid in $dir" >&2
    done
fi
echo "scenario.sh: done; $out"
