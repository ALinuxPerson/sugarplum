#!/bin/bash
# Runs in the Big Sur guest (bash 3.2, python3 from the Command Line Tools). Puts the VM in one reproducible
# state before a scenario: no leftover app windows, dialogs, notifications, screen saver, stuck modifiers or
# stale preferences; front app Finder; only the desktop, Dock and menu bar on screen. Idempotent.
#
#   ./reset.sh [--no-baseline] [--keep APP_NAME]... [--keep-traces] [--out DIR]
#
# SUGARPLUM_HARNESS_SUDO_PASSWORD must be set (sudo, launchctl asuser). One line per step; the last step verifies
# the state and exits 1 (printing the offenders) when it is not as expected; exits 3 when the screen is locked
# (unlock from the Mac with harness/vm/vm-input.sh --vm bigsur unlock). With --out DIR it writes
# reset-windows.json (windows --all --detail), reset-apps.json (apps --detail) and reset-state.txt (this output).
# Steps: baseline settings (persistent, see README), dismiss screen saver/dialog agents, kill regular apps, factory
# Calculator/TextEdit prefs, relaunch the probe, close Finder windows, restart the Dock, input reset, misc, activate Finder.
#   --no-baseline  skip the persistent settings
#   --keep NAME    do not kill the regular app with this name (repeatable)
#   --keep-traces  keep ~/Library/Containers/*/Data/sugarplum-trace and /tmp/sugarplum-trace* (scenario.sh copies them out)
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
probectl="$here/probectl.py"
baseline=1
keep_traces=0
keeps=()
out=""
while [[ $# -gt 0 ]]; do
    case "$1" in
    --no-baseline) baseline=0 ;;
    --keep) keeps+=("$2"); shift ;;
    --keep-traces) keep_traces=1 ;;
    --out) out=$2; shift ;;
    *) echo "usage: reset.sh [--no-baseline] [--keep APP_NAME]... [--keep-traces] [--out DIR]" >&2; exit 2 ;;
    esac
    shift
done
[[ -n ${SUGARPLUM_HARNESS_SUDO_PASSWORD:-} ]] || { echo "reset.sh: set SUGARPLUM_HARNESS_SUDO_PASSWORD" >&2; exit 2; }
. "$here/common.sh"
if [[ -n $out ]]; then
    mkdir -p "$out"
    out=$(cd "$out" && pwd)
    exec > >(tee "$out/reset-state.txt") 2>&1
fi
started=$SECONDS
shopt -s nullglob

step() { echo "reset: $*"; }
reply=""
pc() {
    if ! reply=$("$probectl" "$@" 2>&1); then
        echo "reset: FAIL: probectl $*" >&2
        printf '%s\n' "$reply" >&2
        exit 1
    fi
}
rjson() { printf '%s' "$reply" | python3 -c 'import json, sys; d = json.load(sys.stdin); print(eval(sys.argv[1]))' "$1"; }
wait_probe() {
    local i
    for i in $(seq 1 20); do "$probectl" ping >/dev/null 2>&1 && return 0; sleep 0.5; done
    return 1
}

# ---- (a) baseline ----
# want_default [-currentHost] DOMAIN KEY EXPECTED TYPEFLAG VALUE: writes only when `defaults read` differs
# (a bool reads back as 1/0). DOMAIN may be an absolute plist path without .plist.
want_default() {
    local host=() cur
    if [[ $1 == -currentHost ]]; then host=(-currentHost); shift; fi
    local domain=$1 key=$2 expected=$3 flag=$4 value=$5
    cur=$(gui_user_run /usr/bin/defaults ${host[@]+"${host[@]}"} read "$domain" "$key" 2>/dev/null) || cur="<unset>"
    if [[ $cur == "$expected" ]]; then return 0; fi
    gui_user_run /usr/bin/defaults ${host[@]+"${host[@]}"} write "$domain" "$key" "$flag" "$value"
    step "baseline: $domain $key: $cur -> $expected"
}
textedit_container=$HOME/Library/Containers/com.apple.TextEdit/Data/Library/Preferences/com.apple.TextEdit
# TextEdit is sandboxed: cfprefsd may or may not map the bundle-id domain to the container, so both are written.
apply_textedit_pref() {
    want_default com.apple.TextEdit NSShowAppCentricOpenPanelInsteadOfUntitledFile 0 -bool false
    if [[ -d $HOME/Library/Containers/com.apple.TextEdit/Data/Library ]]; then
        mkdir -p "$(dirname "$textedit_container")"
        want_default "$textedit_container" NSShowAppCentricOpenPanelInsteadOfUntitledFile 0 -bool false
    fi
}
if [[ $baseline -eq 1 ]]; then
    want_default -currentHost com.apple.screensaver idleTime 0 -int 0
    sl=$(gui_user_run /usr/sbin/sysadminctl -screenLock status 2>&1) || sl=""
    if ! grep -qiE 'is off|disabled|not (set|enabled)|off$' <<<"$sl"; then
        slo=$(gui_user_run /usr/sbin/sysadminctl -screenLock off -password "$SUGARPLUM_HARNESS_SUDO_PASSWORD" 2>&1) || true
        step "baseline: screenLock was '$(tr '\n' ' ' <<<"$sl" | sed 's/  */ /g')'; sysadminctl -screenLock off: $(tr '\n' ' ' <<<"$slo" | sed 's/  */ /g')"
    fi
    for key in displaysleep sleep; do
        cur=$(pmset -g | awk -v k="$key" '$1 == k {print $2; exit}')
        if [[ $cur != 0 ]]; then
            as_root pmset -a "$key" 0
            step "baseline: pmset $key: ${cur:-unset} -> 0"
        fi
    done
    want_default com.apple.CrashReporter DialogType none -string none
    want_default NSGlobalDomain NSQuitAlwaysKeepsWindows 0 -bool false
    want_default com.apple.dock show-recents 0 -bool false
    apply_textedit_pref
    if gui_user_run /usr/bin/defaults read NSGlobalDomain AppleInterfaceStyle >/dev/null 2>&1; then
        gui_user_run /usr/bin/defaults delete NSGlobalDomain AppleInterfaceStyle
        step "baseline: AppleInterfaceStyle deleted (light appearance)"
    fi
    if as_root softwareupdate --schedule 2>&1 | grep -qi ' on'; then
        as_root softwareupdate --schedule off >/dev/null 2>&1 || true
        step "baseline: softwareupdate --schedule off"
    fi
    step "baseline ok"
else
    step "baseline skipped (--no-baseline)"
fi

# ---- the probe has to be up for windows/apps queries ----
if ! "$probectl" ping >/dev/null 2>&1; then
    step "starting the probe"
    "$here/launch.sh" --relaunch "$here/SugarplumProbe.app" >/dev/null
    wait_probe || { echo "reset: FAIL: probe does not answer" >&2; exit 1; }
fi

# ---- (b) dismiss ----
shield_windows() {   # prints loginwindow windows at layer >= 2000 that are on screen
    pc windows
    printf '%s' "$reply" | python3 -c '
import json, sys
for w in json.load(sys.stdin).get("windows", []):
    if w.get("owner_name") == "loginwindow" and (w.get("layer") or 0) >= 2000 and w.get("onscreen"):
        print("%s layer=%s" % (w["number"], w["layer"]))
'
}
gui_user_run /usr/bin/caffeinate -u -t 1 || true
pkill -x ScreenSaverEngine 2>/dev/null || true
sleep 1
session_locked() {   # 0 when ioreg's IOConsoleUsers say the screen is locked
    ioreg -n Root -d1 -a | python3 -c '
import plistlib, sys
def walk(o):
    if isinstance(o, dict):
        for u in o.get("IOConsoleUsers", []) or []:
            if u.get("CGSSessionScreenIsLocked"):
                return True
        return any(walk(v) for v in o.values())
    if isinstance(o, list):
        return any(walk(v) for v in o)
    return False
sys.exit(0 if walk(plistlib.loads(sys.stdin.buffer.read())) else 1)
'
}
shield=$(shield_windows)
if session_locked || [[ -n $shield ]]; then
    echo "reset.sh: screen is locked; run harness/vm/vm-input.sh --vm bigsur unlock on the Mac" >&2
    exit 3
fi
for agent in UserNotificationCenter CoreServicesUIAgent "Problem Reporter" SoftwareUpdateNotificationManager "Keychain Circle Notification"; do
    pkill -x "$agent" 2>/dev/null && step "killed $agent" || true
done
notification_center_restart
step "screen saver and dialog agents dismissed, NotificationCenter restarted"

# ---- (c) apps ----
pc apps
victims=$(printf '%s' "$reply" | python3 -c '
import json, sys
keep = {"Finder", "SugarplumProbe"} | set(sys.argv[1:])
for a in json.load(sys.stdin).get("apps", []):
    if a.get("policy") == 0 and a.get("name") not in keep:
        print("%d\t%s" % (a["pid"], a.get("name")))
' ${keeps[@]+"${keeps[@]}"})
while IFS=$'\t' read -r vpid vname; do
    [[ -n $vpid ]] || continue
    kill -9 "$vpid" 2>/dev/null || true
    for _ in $(seq 1 10); do kill -0 "$vpid" 2>/dev/null || break; sleep 0.5; done
    kill -0 "$vpid" 2>/dev/null && { echo "reset: FAIL: $vname ($vpid) survived SIGKILL" >&2; exit 1; }
    step "killed $vname ($vpid)"
done <<<"$victims"
rm -rf "$HOME/Library/Saved Application State"/*.savedState \
    "$HOME"/Library/Containers/*/Data/Library/"Autosave Information"/* "$HOME/Library/Autosave Information"/*
step "saved application state and autosave information removed"

# ---- (d) Calculator and TextEdit preferences to factory ----
for domain in com.apple.calculator com.apple.TextEdit \
    "$HOME/Library/Containers/com.apple.calculator/Data/Library/Preferences/com.apple.calculator" \
    "$HOME/Library/Containers/com.apple.TextEdit/Data/Library/Preferences/com.apple.TextEdit"; do
    gui_user_run /usr/bin/defaults delete "$domain" >/dev/null 2>&1 && step "deleted preferences $domain" || true
done
apply_textedit_pref

# ---- (e) probe (before any newer probe command: a redeployed build only runs after the relaunch) ----
"$here/launch.sh" --relaunch "$here/SugarplumProbe.app" >/dev/null
wait_probe || { echo "reset: FAIL: probe does not answer after the relaunch" >&2; exit 1; }
step "probe relaunched"

# ---- (f) Finder windows ----
pc close-windows --bundle-id com.apple.finder
step "Finder windows: closed $(rjson 'd["closed"]'), remaining $(rjson 'd["remaining"]')"

# ---- (g) Dock ----
as_root launchctl kickstart -k "gui/$gui_uid/com.apple.Dock.agent" </dev/null >/dev/null
ok=0
sleep 1
for _ in $(seq 1 40); do
    if "$probectl" dock-items >/dev/null 2>&1; then ok=1; break; fi
    sleep 0.5
done
[[ $ok -eq 1 ]] || { echo "reset: FAIL: dock_items does not answer after the Dock restart" >&2; exit 1; }
step "Dock restarted"

# ---- (h) input ----
pc input-reset
input_reply=$reply
step "input reset: flags $(rjson 'd["flags_before"]["hid"]') -> $(rjson 'd["flags_after"]["hid"]'), caps after $(rjson 'd["caps_lock_after"]'), input source $(rjson 'd["input_source_before"]') -> $(rjson 'd["input_source_after"]')"
pc menubar
cx=$(rjson 'int(d["displays"][0]["bounds"]["x"] + d["displays"][0]["bounds"]["w"] / 2)')
cy=$(rjson 'int(d["displays"][0]["bounds"]["y"] + d["displays"][0]["bounds"]["h"] / 2)')
pc post move "$cx" "$cy"
step "pointer at $cx,$cy"

# ---- (i) misc ----
gui_user_run /usr/bin/pbcopy
if [[ $keep_traces -eq 0 ]]; then
    rm -rf "$HOME"/Library/Containers/*/Data/sugarplum-trace/* /tmp/sugarplum-trace*/*
    step "stale traces removed"
fi

# ---- (j) Finder to the front ----
pc activate-app --bundle-id com.apple.finder
sleep 1
step "Finder activated"

# ---- (k) verify ----
# A restarted Dock keeps reordering its windows for a moment: wait until two on-screen lists 0.5 s apart agree
# (owner, level, bounds, front-to-back order), at most 5 s, so the snapshot below is the settled stack.
onscreen_sig() {
    pc windows --all --detail >/dev/null
    printf '%s' "$reply" | python3 -c 'import json, sys
print([(w["owner_name"], w.get("level"), w["bounds"]) for w in json.load(sys.stdin)["windows"] if w["onscreen"]])'
}
prev=$(onscreen_sig)
stable=0
for _ in $(seq 1 10); do
    sleep 0.5
    cur=$(onscreen_sig)
    if [[ $cur == "$prev" ]]; then stable=1; break; fi
    prev=$cur
done
[[ $stable -eq 1 ]] || step "warning: the window stack was still changing after 5 s"
pc windows --all --detail >/dev/null
windows_json=$reply
pc apps --detail
apps_json=$reply
pc spaces
spaces_json=$reply
if [[ -n $out ]]; then
    printf '%s\n' "$windows_json" >"$out/reset-windows.json"
    printf '%s\n' "$apps_json" >"$out/reset-apps.json"
fi
echo "$windows_json" >"${TMPDIR:-/tmp}/reset-w.$$"
echo "$apps_json" >"${TMPDIR:-/tmp}/reset-a.$$"
echo "$spaces_json" >"${TMPDIR:-/tmp}/reset-s.$$"
echo "$input_reply" >"${TMPDIR:-/tmp}/reset-i.$$"
set +e
python3 - "${TMPDIR:-/tmp}/reset-w.$$" "${TMPDIR:-/tmp}/reset-a.$$" "${TMPDIR:-/tmp}/reset-s.$$" "${TMPDIR:-/tmp}/reset-i.$$" \
    "$((SECONDS - started))" ${keeps[@]+"${keeps[@]}"} <<'PY'
import json, sys
win, apps, spaces, inp = (json.load(open(p)) for p in sys.argv[1:5])
elapsed = sys.argv[5]
keeps = set(sys.argv[6:])
problems = []
regular = sorted(a["name"] for a in apps["apps"] if a.get("policy") == 0)
expected = sorted({"Finder", "SugarplumProbe"} | keeps)
if regular != expected:
    problems.append("regular apps are %s, expected %s" % (regular, expected))
finder = [a["pid"] for a in apps["apps"] if a.get("name") == "Finder"]
if not finder or apps.get("frontmost_pid") != finder[0]:
    problems.append("front app pid %s is not Finder %s" % (apps.get("frontmost_pid"), finder))
allowed = {"Window Server", "Dock", "Finder", "SystemUIServer", "Control Center", "Spotlight", "TextInputMenuAgent", "SugarplumProbe"}
onscreen = [w for w in win["windows"] if w.get("onscreen")]
for w in onscreen:
    owner, layer = w.get("owner_name"), w.get("layer")
    bad = owner not in allowed
    if owner == "Finder" and layer == 0:
        bad = True              # only the desktop window (layer kCGDesktopIconWindowLevel) may remain
    if owner == "SugarplumProbe" and layer != 25:
        bad = True              # only status items
    if bad:
        problems.append("window %s owner=%s layer=%s bounds=%s name=%r" % (w["number"], owner, layer, w.get("bounds"), w.get("name")))
for d in spaces.get("displays", []):
    n = len(d.get("Spaces", []))
    if n != 1:
        problems.append("display %s has %d spaces" % (d.get("Display Identifier"), n))
if not spaces.get("displays"):
    problems.append("spaces reply has no displays")
if inp.get("modifiers_left") or inp.get("caps_lock_after"):
    problems.append("input_reset left modifiers (flags %s, caps %s)" % (inp.get("flags_after"), inp.get("caps_lock_after")))
if problems:
    for p in problems:
        print("reset: VERIFY FAIL: " + p)
    sys.exit(1)
print("reset ok: %d windows on screen, front Finder, %s s" % (len(onscreen), elapsed))
PY
rc=$?
rm -f "${TMPDIR:-/tmp}"/reset-[wasi].$$
exit $rc
