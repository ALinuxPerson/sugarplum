#!/bin/sh
# Copies the VM-side harness scripts, the SDDM session launcher and desktop file and SDDM conf (stage/sddm/) and a generated askpass helper (from the VM password)
# to ~/sugarplum-work/stage on the VM.
set -e
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
vm_load
harness_dir=$(cd "$here/.." && pwd)
root=$(cd "$harness_dir/.." && pwd)
# shellcheck disable=SC2016 # the remote shell expands HOME
"$here/vm-ssh.sh" 'flock "$HOME/.sugarplum-workspace.lock" sh -s' < "$here/vm-migrate-workspace.sh"
"$harness_dir/shims/build-apple-lsd.sh"
"$here/vm-scp.sh" "$harness_dir"/tests/sugarplum-vm-*.sh "$harness_dir"/tests/sugarplum-vm-*.gdb "$harness_dir"/tests/sugarplum-vm-*.py vm:sugarplum-work/stage/
vm_write_guest_askpass sugarplum-work/stage/vm-askpass.sh
"$here/vm-scp.sh" "$root/config/cache-allowlists/dock-images.txt" vm:sugarplum-work/stage/
"$here/vm-ssh.sh" 'mkdir -p ~/sugarplum-work/stage/sddm'
"$here/vm-scp.sh" "$harness_dir/session/sugarplum-session.sh" vm:sugarplum-work/stage/
"$here/vm-scp.sh" "$harness_dir/session/sddm/sugarplum.desktop" "$harness_dir/session/sddm/sugarplum-sddm.conf" vm:sugarplum-work/stage/sddm/
"$here/vm-ssh.sh" 'chmod 700 ~/sugarplum-work/stage/vm-askpass.sh ~/sugarplum-work/stage/sugarplum-vm-*.sh ~/sugarplum-work/stage/sugarplum-vm-*.py'
