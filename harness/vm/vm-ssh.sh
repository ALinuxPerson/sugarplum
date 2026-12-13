#!/bin/sh
# Runs a command on the Debian 13 development VM (127.0.0.1:2222) with password login,
# so agents need no TTY or key: harness/vm-ssh.sh 'uname -a'
here=$(cd "$(dirname "$0")" && pwd)
SSH_ASKPASS="$here/vm-askpass.sh" SSH_ASKPASS_REQUIRE=force DISPLAY="${DISPLAY:-:0}" \
  exec ssh -o StrictHostKeyChecking=no -o PubkeyAuthentication=no -o ConnectTimeout=8 -p 2222 alp@127.0.0.1 "$@"
