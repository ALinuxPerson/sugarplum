#!/bin/sh
# Runs a command on the selected development VM (SUGARPLUM_HARNESS_VM or a leading --vm debian|bigsur; default debian)
# with password login, so agents need no TTY or key: harness/vm/vm-ssh.sh [--vm NAME] 'uname -a'
here=$(cd "$(dirname "$0")" && pwd)
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
vm_load
SUGARPLUM_HARNESS_ASKPASS_PASSWORD=$VM_PASSWORD SSH_ASKPASS="$here/vm-askpass.sh" SSH_ASKPASS_REQUIRE=force DISPLAY="${DISPLAY:-:0}" \
  exec ssh -o StrictHostKeyChecking=no -o PubkeyAuthentication=no -o ConnectTimeout=8 -p "$VM_PORT" "$VM_USER@$VM_HOST" "$@"
