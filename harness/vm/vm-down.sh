#!/usr/bin/env bash
# Shuts the selected development VM down.
#   harness/vm/vm-down.sh [--vm debian|bigsur] [--timeout SECONDS] [--force]
# Clean path: `sudo shutdown -h now` over SSH (Debian and macOS), wait up to --timeout (default 180 s) for QEMU to exit, then
# QMP system_powerdown (wait 60 s), then QMP quit. --force goes straight to QMP quit. Does nothing if the VM is not running.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
timeout=180
force=0
while (($#)); do
    case $1 in
        --timeout) timeout=${2:?--timeout needs seconds}; shift 2 ;;
        --force) force=1; shift ;;
        *) vm_die "unknown argument '$1' (usage: vm-down.sh [--vm NAME] [--timeout SECONDS] [--force])" ;;
    esac
done
vm_load_dir
if ! vm_is_running; then echo "$VM_NAME VM is not running"; exit 0; fi

wait_exit() { # wait_exit SECONDS
    local t=$SECONDS
    while vm_is_running; do
        ((SECONDS - t < $1)) || return 1
        sleep 2
    done
}

if ((!force)); then
    vm_load
    echo "asking the guest to shut down"
    # The password goes over ssh stdin to sudo -S, never argv.
    printf '%s\n' "$VM_PASSWORD" | "$here/vm-ssh.sh" 'sudo -S -p "" shutdown -h now' >/dev/null 2>&1 || true
    if wait_exit "$timeout"; then echo "$VM_NAME VM is off"; exit 0; fi
    echo "guest did not power off within ${timeout} s; sending QMP system_powerdown"
    vm_qmp system_powerdown || true
    if wait_exit 60; then echo "$VM_NAME VM is off"; exit 0; fi
    echo "still running; sending QMP quit"
fi
vm_qmp quit || true
wait_exit 15 || vm_die "QEMU is still running (pid $(cat "$VM_DIR/qemu.pid"))"
echo "$VM_NAME VM is off"
