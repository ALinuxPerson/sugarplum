#!/bin/sh
# scp to or from the selected development VM (SUGARPLUM_HARNESS_VM or a leading --vm NAME); prefix remote paths with "vm:".
#   harness/vm/vm-scp.sh [--vm NAME] local-file vm:sugarplum-work/stage/
#   harness/vm/vm-scp.sh -r 'vm:sugarplum-work/logs/<run>/*' /path/to/dir/
here=$(cd "$(dirname "$0")" && pwd)
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
vm_load
args=
for a in "$@"; do
  case $a in vm:*) a="$VM_USER@$VM_HOST:${a#vm:}" ;; esac
  args="$args '$(printf %s "$a" | sed "s/'/'\\\\''/g")'"
done
eval "set -- $args"
SUGARPLUM_HARNESS_ASKPASS_PASSWORD=$VM_PASSWORD SSH_ASKPASS="$here/vm-askpass.sh" SSH_ASKPASS_REQUIRE=force DISPLAY="${DISPLAY:-:0}" \
  exec scp -q -o StrictHostKeyChecking=no -o PubkeyAuthentication=no -P "$VM_PORT" "$@"
