# shellcheck shell=sh
# Sourced (POSIX sh) by the host-side VM helpers; never run directly. The caller sets `here` to harness/vm first.
# Selects which development VM the helpers address and resolves its settings:
#   SUGARPLUM_HARNESS_VM = debian (default, the Darling test VM) | bigsur (x86_64 macOS reference VM); a leading `--vm NAME` wins.
#   For VM in DEBIAN, BIGSUR: SUGARPLUM_HARNESS_<VM>_VM_DIR (the QEMU VM folder), _VM_USER, _VM_PASSWORD, optional _VM_PORT
#   (default: SSH_PORT= from $VM_DIR/vm.conf, else 2222 / 2223). SUGARPLUM_HARNESS_QEMU_IMG names qemu-img.
# Values come from the environment first, then from the gitignored repo-root .env (parsed with sed, never sourced, so values
# may contain spaces). Passwords are never printed.
# Usage in a script: `. "$here/vm-env.sh"; vm_args "$@"; shift "$VM_SHIFT"; vm_load` (vm_load needs user and password).
# shellcheck disable=SC2154,SC2034 # `here` comes from the caller; the VM_* results are read by it

vm_root=$(cd "$here/../.." && pwd)

vm_die() { printf '%s: %s\n' "${0##*/}" "$*" >&2; exit 1; }

# vm_env_get NAME: the environment value if set and non-empty, else the last NAME= line of .env (outer quotes stripped).
vm_env_get() {
  eval "vm__v=\${$1:-}"
  if [ -z "$vm__v" ] && [ -f "$vm_root/.env" ]; then
    vm__v=$(sed -nE "s/^(export[[:space:]]+)?$1=(.*)\$/\\2/p" "$vm_root/.env" | tail -n 1)
    case $vm__v in
      \"*\") vm__v=${vm__v#\"}; vm__v=${vm__v%\"} ;;
      \'*\') vm__v=${vm__v#\'}; vm__v=${vm__v%\'} ;;
    esac
  fi
  printf '%s' "$vm__v"
}

vm_select() {
  case $1 in
    debian) VM_NAME=debian; VM_UPPER=DEBIAN; vm__default_port=2222 ;;
    bigsur) VM_NAME=bigsur; VM_UPPER=BIGSUR; vm__default_port=2223 ;;
    *) vm_die "unknown VM '$1' (expected debian or bigsur)" ;;
  esac
  export SUGARPLUM_HARNESS_VM=$VM_NAME
}

# vm_select_env: selects from SUGARPLUM_HARNESS_VM (default debian); for scripts that take no --vm argument.
vm_select_env() { vm__sel=$(vm_env_get SUGARPLUM_HARNESS_VM); vm_select "${vm__sel:-debian}"; }

# vm_args "$@": selects the VM from a leading `--vm NAME` / `--vm=NAME`, else SUGARPLUM_HARNESS_VM, else debian.
# Sets VM_SHIFT to the number of arguments consumed (use `shift "$VM_SHIFT"`).
vm_args() {
  VM_SHIFT=0
  case ${1:-} in
    --vm) [ $# -ge 2 ] || vm_die '--vm needs a name (debian or bigsur)'; vm_select "$2"; VM_SHIFT=2 ;;
    --vm=*) vm_select "${1#--vm=}"; VM_SHIFT=1 ;;
    *) vm_select_env ;;
  esac
}

# vm_require NAME: for scripts that only make sense on one VM.
vm_require() {
  [ "$VM_NAME" = "$1" ] || vm_die "only works with the $1 VM (selected: $VM_NAME); unset SUGARPLUM_HARNESS_VM or pass --vm $1"
}

vm_need() { # vm_need SUFFIX: value of SUGARPLUM_HARNESS_<VM>_VM_<SUFFIX> or die naming it
  vm__v=$(vm_env_get "SUGARPLUM_HARNESS_${VM_UPPER}_VM_$1")
  [ -n "$vm__v" ] || vm_die "SUGARPLUM_HARNESS_${VM_UPPER}_VM_$1 is not set (environment or .env)"
  printf '%s' "$vm__v"
}

# vm_load_dir: sets VM_DIR (required).
vm_load_dir() { VM_DIR=$(vm_need DIR); [ -d "$VM_DIR" ] || vm_die "SUGARPLUM_HARNESS_${VM_UPPER}_VM_DIR is not a directory: $VM_DIR"; }

# vm_load: sets VM_HOST, VM_PORT, VM_USER, VM_PASSWORD (and VM_DIR when configured, which only supplies the port).
vm_load() {
  VM_HOST=127.0.0.1
  VM_USER=$(vm_need USER)
  VM_PASSWORD=$(vm_need PASSWORD)
  case $VM_PASSWORD in *'
'*) vm_die "SUGARPLUM_HARNESS_${VM_UPPER}_VM_PASSWORD must be a single line" ;; esac
  VM_DIR=$(vm_env_get "SUGARPLUM_HARNESS_${VM_UPPER}_VM_DIR")
  VM_PORT=$(vm_env_get "SUGARPLUM_HARNESS_${VM_UPPER}_VM_PORT")
  if [ -z "$VM_PORT" ] && [ -f "$VM_DIR/vm.conf" ]; then
    VM_PORT=$(sed -nE 's/^SSH_PORT=[[:space:]"'"'"']*([0-9]+).*$/\1/p' "$VM_DIR/vm.conf" | tail -n 1)
  fi
  [ -n "$VM_PORT" ] || VM_PORT=$vm__default_port
  case $VM_PORT in *[!0-9]*) vm_die "bad SSH port '$VM_PORT'" ;; esac
}

# vm_is_running: true when $VM_DIR/qemu.pid names a live process.
vm_is_running() {
  vm__pid=$(cat "$VM_DIR/qemu.pid" 2>/dev/null) || return 1
  case $vm__pid in ''|*[!0-9]*) return 1 ;; esac
  kill -0 "$vm__pid" 2>/dev/null
}

# vm_qmp COMMAND [ARGUMENTS_JSON]: sends one QMP command (for example system_powerdown, quit or
# screendump '{"filename": "/abs/x.ppm"}') to $VM_DIR/qmp.sock. Exits non-zero and prints the QMP error on failure.
vm_qmp() {
  python3 -I -c '
import json, socket, sys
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
            return None
        msg = json.loads(line)
        if "return" in msg or "error" in msg:
            return msg
f.readline()
send("qmp_capabilities")
r = send(sys.argv[2], json.loads(sys.argv[3]) if len(sys.argv) > 3 else None)
if r is not None and "error" in r:
    sys.exit("qmp: " + str(r["error"]))
' "$VM_DIR" "$@"
}

# vm_guest_askpass_content: a /bin/sh script that prints the VM password (used as SUDO_ASKPASS on the Debian guest).
vm_guest_askpass_content() {
  printf '#!/bin/sh\n# Generated by harness/vm/vm-env.sh from the VM password; do not copy off the VM.\nprintf '"'"'%%s\\n'"'"' '"'"'%s'"'"'\n' \
    "$(printf '%s' "$VM_PASSWORD" | sed "s/'/'\\\\''/g")"
}

# vm_write_guest_askpass PATH: installs the generated askpass at PATH (relative to the guest home) with mode 700, written
# through a temporary name and renamed. The content goes over ssh stdin, never argv.
vm_write_guest_askpass() {
  vm__q=$(printf '%s' "$1" | sed "s/'/'\\\\''/g")
  vm_guest_askpass_content | "$here/vm-ssh.sh" "umask 077; p='$vm__q'; mkdir -p \"\$(dirname \"\$p\")\" && cat > \"\$p.new\" && chmod 700 \"\$p.new\" && mv -f \"\$p.new\" \"\$p\""
}
