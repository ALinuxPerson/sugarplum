#!/bin/sh
# Types and presses keys in the selected development VM through QEMU's QMP (`send-key` on $VM_DIR/qmp.sock), which
# goes through the virtual keyboard, so it also reaches loginwindow (injected CGEventPost input does not). Host (Mac) side.
#
#   harness/vm/vm-input.sh [--vm NAME] type TEXT          type TEXT with a US layout (shift for capitals and shifted symbols)
#   harness/vm/vm-input.sh [--vm NAME] key QCODE[+QCODE...]...   press each chord in turn, e.g. key ctrl+alt+delete ret
#   harness/vm/vm-input.sh --vm bigsur unlock             wake and unlock the Big Sur guest's screen (bigsur only)
#
# Keys are paced (hold 50 ms, 40 ms apart). `type` prints only the length of the text. `unlock` asks the guest over
# SSH (`ioreg -n Root -d1 -a`: IOConsoleUsers CGSSessionScreenIsLocked, and a running ScreenSaverEngine), prints
# "not locked" and exits 0 when there is nothing to do, else wakes the display (shift), waits 1.5 s, types the password
# (SUGARPLUM_HARNESS_BIGSUR_VM_PASSWORD from the environment or .env; never printed, logged or put on a command line),
# presses ret and polls up to 10 s; exit 0 once unlocked, 1 otherwise. No `set -x` here.
here=$(cd "$(dirname "$0")" && pwd)
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
[ $# -ge 1 ] || vm_die 'usage: vm-input.sh [--vm NAME] type TEXT | key QCODE[+QCODE...]... | unlock'
cmd=$1; shift
vm_load
vm_load_dir
vm_is_running || vm_die "the $VM_NAME VM is not running ($VM_DIR/qemu.pid)"

# keys_py MODE [ARGS...]: MODE type (text on stdin), chords (ARGS are chords). One QMP connection for all keys.
keys_py() {
  python3 -I -c '
import json, socket, sys, time
mode = sys.argv[2]
plain = {c: c for c in "abcdefghijklmnopqrstuvwxyz0123456789"}
plain.update({" ": "spc", "\n": "ret", "\t": "tab", "-": "minus", "=": "equal", "[": "bracket_left", "]": "bracket_right",
              "\\": "backslash", ";": "semicolon", "\x27": "apostrophe", "`": "grave_accent", ",": "comma", ".": "dot", "/": "slash"})
shifted = {"!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0", "_": "minus",
           "+": "equal", "{": "bracket_left", "}": "bracket_right", "|": "backslash", ":": "semicolon", "\"": "apostrophe",
           "~": "grave_accent", "<": "comma", ">": "dot", "?": "slash"}
chords = []
if mode == "type":
    text = sys.stdin.read()
    for ch in text:
        if ch in plain:
            chords.append([plain[ch]])
        elif ch in shifted:
            chords.append(["shift", shifted[ch]])
        elif ch.isalpha() and ch.lower() in plain and ch.isascii():
            chords.append(["shift", ch.lower()])
        else:
            sys.exit("vm-input: no US key for character %r" % ch)
    print("typing %d characters" % len(text))
else:
    chords = [c.split("+") for c in sys.argv[3:]]
s = socket.socket(socket.AF_UNIX)
s.settimeout(10)
s.connect(sys.argv[1] + "/qmp.sock")
f = s.makefile("rw")
def send(cmd, args=None):
    req = {"execute": cmd}
    if args:
        req["arguments"] = args
    f.write(json.dumps(req) + "\n")
    f.flush()
    while True:
        line = f.readline()
        if not line:
            sys.exit("qmp: connection closed")
        msg = json.loads(line)
        if "return" in msg:
            return
        if "error" in msg:
            sys.exit("qmp: " + str(msg["error"]))
f.readline()
send("qmp_capabilities")
for chord in chords:
    send("send-key", {"keys": [{"type": "qcode", "data": k} for k in chord], "hold-time": 50})
    time.sleep(0.04)
' "$VM_DIR" "$@"
}

# guest_state: prints ok, saver or locked.
guest_state() {
  "$here/vm-ssh.sh" --vm "$VM_NAME" 'if ioreg -n Root -d1 -a | python3 -c "
import plistlib, sys
def walk(o):
    if isinstance(o, dict):
        for u in o.get(\"IOConsoleUsers\", []) or []:
            if u.get(\"CGSSessionScreenIsLocked\"):
                return True
        return any(walk(v) for v in o.values())
    if isinstance(o, list):
        return any(walk(v) for v in o)
    return False
sys.exit(0 if walk(plistlib.loads(sys.stdin.buffer.read())) else 1)
"; then echo locked; elif pgrep -x ScreenSaverEngine >/dev/null; then echo saver; else echo ok; fi' 2>/dev/null
}

case $cmd in
  type)
    [ $# -ge 1 ] || vm_die 'type needs TEXT'
    printf '%s' "$*" | keys_py type
    ;;
  key)
    [ $# -ge 1 ] || vm_die 'key needs at least one QCODE[+QCODE...]'
    keys_py chords "$@"
    ;;
  unlock)
    vm_require bigsur
    state=$(guest_state) || vm_die "cannot ask the guest for its lock state over SSH"
    if [ "$state" = ok ]; then echo "not locked"; exit 0; fi
    echo "guest state: $state; waking"
    keys_py chords shift
    sleep 1.5
    state=$(guest_state) || state=locked
    if [ "$state" = locked ]; then
      echo "locked; typing the password"
      printf '%s' "$VM_PASSWORD" | keys_py type >/dev/null
      sleep 0.3
      keys_py chords ret
    fi
    i=0
    while [ $i -lt 10 ]; do
      sleep 1
      state=$(guest_state) || state=locked
      if [ "$state" = ok ]; then echo "unlocked"; exit 0; fi
      i=$((i + 1))
    done
    echo "vm-input: still $state after 10 s" >&2
    exit 1
    ;;
  *) vm_die "unknown command $cmd (type, key, unlock)" ;;
esac
