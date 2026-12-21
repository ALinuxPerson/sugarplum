#!/usr/bin/env bash
# Copies the VM-side harness scripts, the SDDM session launcher and desktop file and SDDM conf (stage/sddm/) and a generated askpass helper (from the VM password)
# to ~/sugarplum-work/stage on the VM. Also brings the overlay trees every prefix is refreshed from (stage/bootstrap/overlays
# and finder-overlay, see vm-trees.sh) up to date with the local dist/overlays, so a rebuilt SkyLight reaches every runner
# without `just vm-bootstrap`. When dist/macos-probe/libsugarplum-trace.dylib exists (harness/macos-probe/build.sh) it is
# copied to stage/ too, for SUGARPLUM_HARNESS_SKYLIGHT_TRACE=1 runs (see macos-probe/README.md, "Under Darling"). It copies a tree only when its signature differs and builds nothing: run
# `bash overlays/build-compat-overlays.sh` (and build-finder-compat.sh for the Finder eligibility dylib) first.
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=vm-env.sh
. "$here/vm-env.sh"
vm_select_env
vm_require debian
vm_load
harness_dir=$(cd "$here/.." && pwd)
root=$(cd "$harness_dir/.." && pwd)
log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
# shellcheck source=vm-trees.sh
. "$here/vm-trees.sh"
# shellcheck disable=SC2016 # the remote shell expands HOME
"$here/vm-ssh.sh" 'flock "$HOME/.sugarplum-workspace.lock" sh -s' < "$here/vm-migrate-workspace.sh"
"$harness_dir/shims/build-apple-lsd.sh"
"$here/vm-scp.sh" "$harness_dir"/tests/sugarplum-vm-*.sh "$harness_dir"/tests/sugarplum-vm-*.gdb "$harness_dir"/tests/sugarplum-vm-*.py vm:sugarplum-work/stage/
vm_write_guest_askpass sugarplum-work/stage/vm-askpass.sh
if [[ -f "$root/dist/macos-probe/libsugarplum-trace.dylib" ]]; then
    "$here/vm-scp.sh" "$root/dist/macos-probe/libsugarplum-trace.dylib" vm:sugarplum-work/stage/
fi
"$here/vm-scp.sh" "$root/config/cache-allowlists/dock-images.txt" vm:sugarplum-work/stage/
for binary in probes/memory-entry-probe probes/skylight-client-probe relay/sugarplum-mach-relay; do
    if [[ -f "$root/dist/overlays/$binary" ]]; then
        "$here/vm-scp.sh" "$root/dist/overlays/$binary" vm:sugarplum-work/stage/
        "$here/vm-ssh.sh" "chmod 755 ~/sugarplum-work/stage/${binary##*/}"
    fi
done
"$here/vm-ssh.sh" 'mkdir -p ~/sugarplum-work/stage/sddm'
"$here/vm-scp.sh" "$harness_dir/session/sugarplum-session.sh" vm:sugarplum-work/stage/
"$here/vm-scp.sh" "$harness_dir/session/sddm/sugarplum.desktop" "$harness_dir/session/sddm/sugarplum-sddm.conf" vm:sugarplum-work/stage/sddm/
"$here/vm-ssh.sh" 'chmod 700 ~/sugarplum-work/stage/vm-askpass.sh ~/sugarplum-work/stage/sugarplum-vm-*.sh ~/sugarplum-work/stage/sugarplum-vm-*.py'

if overlay_trees_built; then
    scratch=$(mktemp -d "$root/dist/.vm-stage.XXXXXX")
    trap 'rm -rf "$scratch"' EXIT
    overlay_trees_prepare "$scratch"
    while IFS='|' read -r name tree dest; do
        stage_tree "$name" "$tree" "$dest"
    done < <(overlay_tree_table "$scratch")
else
    echo 'dist/overlays is incomplete; left the VM overlay trees as they were (run overlays/build-compat-overlays.sh and harness/shims/build-finder-compat.sh)' >&2
fi
