#!/usr/bin/env bash
# Offline check (no VM) of the overlay trees in harness/vm/vm-trees.sh, which `just vm-stage` and `just vm-bootstrap`
# stage for sugarplum-vm-prefix.sh: they have the layout the prefix sync reads, the signature follows file content
# and not mtimes, and an incomplete dist/overlays is detected.
set -Eeuo pipefail
here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "$here/../.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
root=$tmp/repo here=$repo/harness/vm
mkdir -p "$root/harness/tools" "$root/dist/overlays/finder"
cp "$repo/harness/tools/tree-sig.py" "$root/harness/tools/"
log() { :; }
die() { echo "FAIL: $*" >&2; exit 1; }
# shellcheck source=harness/vm/vm-trees.sh
. "$repo/harness/vm/vm-trees.sh"
fail() { echo "FAIL: $*" >&2; exit 1; }

overlay_trees_built && fail 'empty dist/overlays counts as built'
sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A
mkdir -p "$root/dist/overlays/$sky" "$root/dist/overlays/usr/lib/system"
echo one > "$root/dist/overlays/$sky/SkyLight"
echo crash > "$root/dist/overlays/usr/lib/libdarling_crash_trace.dylib"
overlay_trees_built && fail 'missing Finder eligibility dylib counts as built'
echo finder > "$root/dist/overlays/finder/libsystem_eligibility.dylib"
echo main > "$root/dist/overlays/usr/lib/system/libsystem_eligibility.dylib"
overlay_trees_built || fail 'complete dist/overlays not recognised'

overlay_trees_prepare "$tmp/a"
[[ $(cat "$tmp/a/overlays/$sky/SkyLight") == one && -s $tmp/a/overlays/usr/lib/libdarling_crash_trace.dylib \
    && $(cat "$tmp/a/finder-overlay/libsystem_eligibility.dylib") == finder && ! -e $tmp/a/overlays/finder ]] || fail 'tree layout'
[[ $(overlay_tree_table "$tmp/a") == "overlays|$tmp/a/overlays|sugarplum-work/stage/bootstrap/overlays"$'\n'"finder-overlay|$tmp/a/finder-overlay|sugarplum-work/stage/bootstrap/finder-overlay" ]] || fail 'tree table'

before=$(tree_sig "$tmp/a/overlays")
touch -t 200001010000 "$tmp/a/overlays/$sky/SkyLight"
[[ $(tree_sig "$tmp/a/overlays") == "$before" ]] || fail 'signature follows mtimes'
echo two > "$root/dist/overlays/$sky/SkyLight"
overlay_trees_prepare "$tmp/b"
[[ $(tree_sig "$tmp/b/overlays") != "$before" ]] || fail 'signature ignores a rebuilt SkyLight'
echo 'vm-trees: ok'
