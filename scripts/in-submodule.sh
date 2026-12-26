#!/usr/bin/env bash
# in-submodule.sh NAME COMMAND...: run COMMAND in the folder of a submodule and in its own development shell (its flake), so
# that a build from here uses the same tools as one in the submodule. Paths in COMMAND must be absolute or relative to it.
set -euo pipefail
[[ $# -ge 2 ]] || { echo "Usage: $0 NAME COMMAND..." >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
name=$1
shift
# Without its files, Git and Nix would silently take the metarepo instead.
[[ -e $root/$name/.git && -e $root/$name/flake.nix ]] ||
    { echo "in-submodule: $name is not checked out; run git submodule update --init" >&2; exit 1; }
cd "$root/$name"
exec nix develop . -c "$@"
