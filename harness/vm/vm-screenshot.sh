#!/usr/bin/env bash
# Captures the screen of a running development VM through QMP `screendump`.
#   harness/vm/vm-screenshot.sh [--vm debian|bigsur] [OUT.png]
# Default OUT: logs/vm/<vm>/screenshot-<YYYYmmdd-HHMMSS>.png under the repo root. Prints the output path.
# This is QEMU's own framebuffer, so it works before anyone logs in. screendump grabs the default console only: with
# several heads or a virtio-gpu scanout, other displays are not captured. This QEMU build has no libpng, so QEMU writes a
# PPM into a temporary directory and `sips` converts it to PNG.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_args "$@"; shift "$VM_SHIFT"
(($# <= 1)) || vm_die 'usage: vm-screenshot.sh [--vm NAME] [OUT.png]'
vm_load_dir
vm_is_running || vm_die "the $VM_NAME VM is not running"
out=${1:-$vm_root/logs/vm/$VM_NAME/screenshot-$(date +%Y%m%d-%H%M%S).png}
mkdir -p "$(dirname "$out")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
vm_qmp screendump "{\"filename\": \"$tmp/screen.ppm\"}"
[[ -s $tmp/screen.ppm ]] || vm_die 'QEMU wrote no screendump'
sips -s format png "$tmp/screen.ppm" --out "$out" >/dev/null
echo "$out"
