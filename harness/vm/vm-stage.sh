#!/bin/sh
# Copies the VM-side harness scripts, the SDDM session launcher and desktop file and SDDM conf (stage/sddm/) and the askpass helper
# to ~/aqua4darling-work/stage on the VM.
set -e
here=$(cd "$(dirname "$0")" && pwd)
harness_dir=$(cd "$here/.." && pwd)
root=$(cd "$harness_dir/.." && pwd)
"$harness_dir/shims/build-apple-lsd.sh"
"$here/vm-scp.sh" "$harness_dir"/tests/aqua-vm-*.sh "$harness_dir"/tests/aqua-vm-*.gdb "$harness_dir"/tests/aqua-vm-*.py "$here/vm-askpass.sh" vm:aqua4darling-work/stage/
"$here/vm-scp.sh" "$root/config/cache-allowlists/dock-images.txt" vm:aqua4darling-work/stage/
"$here/vm-ssh.sh" 'mkdir -p ~/aqua4darling-work/stage/sddm'
"$here/vm-scp.sh" "$harness_dir/session/aqua4darling-session.sh" vm:aqua4darling-work/stage/
"$here/vm-scp.sh" "$harness_dir/session/sddm/aqua4darling.desktop" "$harness_dir/session/sddm/aqua4darling-sddm.conf" vm:aqua4darling-work/stage/sddm/
"$here/vm-ssh.sh" 'chmod 700 ~/aqua4darling-work/stage/vm-askpass.sh ~/aqua4darling-work/stage/aqua-vm-*.sh ~/aqua4darling-work/stage/aqua-vm-*.py'
