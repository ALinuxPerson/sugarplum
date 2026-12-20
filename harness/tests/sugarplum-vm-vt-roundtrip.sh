#!/bin/bash
# VM-side check that KDE (on whichever VT it runs) survives a VT round trip without our compositor (ROADMAP milestone 4, step 1).
# Usage: bash sugarplum-vm-vt-roundtrip.sh VT... (for example 2 8). Keeps one uinput absolute pointer alive across the
# switches, then reads KWin's cursor through a KWin script, logs the DRM debugfs client list and takes a Spectacle
# screenshot after each return. Restores KDE's VT on exit. Logs go to ~/sugarplum-work/logs/vt-roundtrip-<time>/.
set -u
export SUDO_ASKPASS=$HOME/sugarplum-work/stage/vm-askpass.sh
export DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus XDG_RUNTIME_DIR=/run/user/1000 WAYLAND_DISPLAY=wayland-0
out=${SUGARPLUM_HARNESS_VT_ROUNDTRIP_OUT:-$HOME/sugarplum-work/logs/vt-roundtrip-$(date +%Y%m%d-%H%M%S)}
mkdir -p "$out"
exec > >(tee "$out/roundtrip.log") 2>&1
stage=${stage:-$HOME/sugarplum-work/stage}
# shellcheck source=harness/tests/sugarplum-vm-vt.sh
source "$stage/sugarplum-vm-vt.sh"
read -r kde home < <(aqua_vt_home) || { echo 'no live KDE session on seat0'; exit 1; }
restore() { [ "$(cat /sys/class/tty/tty0/active)" = "tty$home" ] || { echo "trap: restoring tty$home"; sudo -A chvt "$home"; }; }
trap restore EXIT

ts() { printf '[%s] ' "$(date +%H:%M:%S.%3N)"; }
state() {
  ts; echo "$1: active=$(cat /sys/class/tty/tty0/active) kde_session_active=$(loginctl show-session "$kde" -p Active --value)"
  sudo -A cat /sys/kernel/debug/dri/0/clients | awk 'NR==1 || $3==0' | sed 's/^/    /'
}
cursor() {
  local f id; f=$(mktemp /tmp/sugarplum-cursor-XXXX.js)
  echo "print(\"sugarplum-cursor $1 \" + workspace.cursorPos.x + \",\" + workspace.cursorPos.y);" > "$f"
  id=$(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$f" a4dcursor)
  qdbus6 org.kde.KWin /Scripting/Script"$id" org.kde.kwin.Script.run >/dev/null; sleep 0.4
  qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.unloadScript a4dcursor >/dev/null; rm -f "$f"
  ts; journalctl --user --since "-5s" --no-pager -o cat | grep "sugarplum-cursor $1 " | tail -1
}

# Persistent absolute pointer: one uinput device for the whole probe, moved by lines "FX,FY" on stdin.
coproc PTR { sudo -A /usr/bin/python3 -I -c '
import importlib.util, sys, time, struct
spec = importlib.util.spec_from_file_location("inp", sys.argv[1]); inp = importlib.util.module_from_spec(spec); spec.loader.exec_module(inp)
d = inp.Device("vt", 600)
d.ioctl(inp.UI_SET_EVBIT, inp.EV_KEY); d.ioctl(inp.UI_SET_EVBIT, inp.EV_ABS); d.ioctl(inp.UI_SET_KEYBIT, inp.BTN_LEFT)
for a in (inp.ABS_X, inp.ABS_Y):
    d.ioctl(inp.UI_SET_ABSBIT, a); d.ioctl(inp.UI_ABS_SETUP, struct.pack("H2xiiiiii", a, 0, 0, inp.ABS_MAX, 0, 0, 0))
d.setup(b"Aqua VT roundtrip pointer", 3); d.create(); time.sleep(1.0); print("ready", flush=True)
for line in sys.stdin:
    fx, fy = (float(v) for v in line.split(","))
    ax, ay = inp.clamp_abs(fx * inp.ABS_MAX), inp.clamp_abs(fy * inp.ABS_MAX)
    d.emit(inp.EV_ABS, inp.ABS_X, min(ax + 97, inp.ABS_MAX)); d.emit(inp.EV_ABS, inp.ABS_Y, min(ay + 97, inp.ABS_MAX)); d.sync()
    d.emit(inp.EV_ABS, inp.ABS_X, ax); d.emit(inp.EV_ABS, inp.ABS_Y, ay); d.sync()
    print("moved", ax, ay, flush=True)
d.teardown(True, 0)
' "$(dirname "$0")/sugarplum-vm-input.py"; }
read -r -t 10 line <&"${PTR[0]}"; ts; echo "pointer: $line"

for vt in "$@"; do
  echo "=== round trip to vt$vt ==="
  state before
  echo 0.25,0.25 >&"${PTR[1]}"; read -r -t 5 line <&"${PTR[0]}"; ts; echo "pointer $line"; sleep 0.5; cursor "before-vt$vt"
  ts; echo "chvt $vt"; sudo -A chvt "$vt"; sleep 3
  state "on vt$vt"
  ts; echo "chvt $home"; sudo -A chvt "$home"; sleep 3
  state "back on tty$home"
  echo 0.75,0.75 >&"${PTR[1]}"; read -r -t 5 line <&"${PTR[0]}"; ts; echo "pointer $line"; sleep 0.5; cursor "after-vt$vt"
  QT_QPA_PLATFORM=wayland timeout 20 spectacle -b -n -o "$out/after-vt$vt.png" >/dev/null 2>&1; ts; echo "screenshot rc=$? $(stat -c %s "$out/after-vt$vt.png" 2>/dev/null) bytes"
  journalctl --user --since "-12s" --no-pager -o short-precise _COMM=kwin_wayland | grep -iE "drm|session|libinput|output|error" | tail -8 | sed 's/^/    kwin: /'
done
ptr_in=${PTR[1]}; exec {ptr_in}>&-; wait "$PTR_PID" 2>/dev/null
echo "logs: $out"
