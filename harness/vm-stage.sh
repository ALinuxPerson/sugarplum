#!/bin/sh
# Copies the VM-side harness scripts, the SDDM session launcher and desktop file and SDDM conf (stage/sddm/) and the askpass helper
# to ~/aqua4darling-work/stage on the VM.
set -e
here=$(cd "$(dirname "$0")" && pwd)
case ${A4D_HARNESS_LSD:-apple} in
    apple) "$here/build-apple-lsd.sh" ;;
    rust) ;;
    *) echo 'Expected A4D_HARNESS_LSD=apple or rust' >&2; exit 2 ;;
esac
"$here/vm-scp.sh" "$here"/aqua-vm-*.sh "$here"/aqua-vm-*.gdb "$here"/aqua-vm-*.py "$here/vm-askpass.sh" vm:aqua4darling-work/stage/
"$here/vm-scp.sh" "$here/../dist/experiments/big-sur-cache/dock-images.txt" vm:aqua4darling-work/stage/
"$here/vm-ssh.sh" 'mkdir -p ~/aqua4darling-work/stage/sddm'
"$here/vm-scp.sh" "$here/aqua4darling-session.sh" vm:aqua4darling-work/stage/
"$here/vm-scp.sh" "$here/sddm/aqua4darling.desktop" "$here/sddm/aqua4darling-sddm.conf" vm:aqua4darling-work/stage/sddm/
"$here/vm-ssh.sh" 'chmod 700 ~/aqua4darling-work/stage/vm-askpass.sh ~/aqua4darling-work/stage/aqua-vm-*.sh ~/aqua4darling-work/stage/aqua-vm-*.py'
