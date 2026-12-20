#!/usr/bin/env bash
# Starts the selected development VM and waits until SSH answers.
#   harness/vm/vm-up.sh [--vm debian|bigsur] [--timeout SECONDS] [-- START_ARGS...]
# Launches "$VM_DIR/start.sh START_ARGS" detached (nohup, cwd VM_DIR, output in $VM_DIR/start.log; start.sh opens the QEMU
# window), waits for qemu.pid, then polls vm-ssh.sh until the guest answers. Default timeout 900 s (emulated x86 guests boot
# slowly). If the VM is already running, only waits for SSH.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
timeout=900
while (($#)); do
    case $1 in
        --timeout) timeout=${2:?--timeout needs seconds}; shift 2 ;;
        --) shift; break ;;
        *) vm_die "unknown argument '$1' (usage: vm-up.sh [--vm NAME] [--timeout SECONDS] [-- START_ARGS...])" ;;
    esac
done
vm_load_dir
vm_load
[[ -x $VM_DIR/start.sh ]] || vm_die "$VM_DIR/start.sh is missing or not executable"

start=$SECONDS
if vm_is_running; then
    echo "$VM_NAME VM already running (pid $(cat "$VM_DIR/qemu.pid")); waiting for SSH"
else
    echo "starting $VM_NAME VM: start.sh $* (log: $VM_DIR/start.log)"
    (cd "$VM_DIR" && exec nohup ./start.sh "$@" > start.log 2>&1 < /dev/null) &
    launcher=$!
    while ! vm_is_running; do
        if ! kill -0 "$launcher" 2>/dev/null; then
            tail -n 20 "$VM_DIR/start.log" >&2 || true
            vm_die "start.sh exited before QEMU came up"
        fi
        ((SECONDS - start < 120)) || vm_die "qemu.pid did not appear within 120 s (see $VM_DIR/start.log)"
        sleep 1
    done
    echo "qemu is up (pid $(cat "$VM_DIR/qemu.pid")); waiting for SSH on 127.0.0.1:$VM_PORT"
fi

last=$SECONDS
until "$here/vm-ssh.sh" true >/dev/null 2>&1; do
    vm_is_running || vm_die "$VM_NAME VM stopped while waiting for SSH (see $VM_DIR/start.log)"
    if ((SECONDS - start >= timeout)); then vm_die "SSH did not answer within ${timeout} s"; fi
    if ((SECONDS - last >= 30)); then echo "  still waiting for SSH ($((SECONDS - start)) s)"; last=$SECONDS; fi
    sleep 5
done
echo "$VM_NAME VM is reachable over SSH after $((SECONDS - start)) s"
