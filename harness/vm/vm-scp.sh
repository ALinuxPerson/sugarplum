#!/bin/sh
# scp to or from the development VM; prefix remote paths with "vm:".
#   harness/vm-scp.sh local-file vm:aqua4darling-work/stage/
#   harness/vm-scp.sh -r 'vm:aqua4darling-work/logs/<run>/*' /path/to/dir/
here=$(cd "$(dirname "$0")" && pwd)
args=
for a in "$@"; do
  case $a in vm:*) a="alp@127.0.0.1:${a#vm:}" ;; esac
  args="$args '$(printf %s "$a" | sed "s/'/'\\\\''/g")'"
done
eval "set -- $args"
SSH_ASKPASS="$here/vm-askpass.sh" SSH_ASKPASS_REQUIRE=force DISPLAY="${DISPLAY:-:0}" \
  exec scp -q -o StrictHostKeyChecking=no -o PubkeyAuthentication=no -P 2222 "$@"
