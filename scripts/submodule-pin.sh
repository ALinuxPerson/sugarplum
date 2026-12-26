#!/usr/bin/env bash
# submodule-pin.sh NAME [url]: print the commit of the submodule NAME that this repository pins (the staged one, if it differs
# from the committed one), or its address in .gitmodules. The submodule need not be checked out: darling and darling-dyld are
# not (`update = none`), and the pins are the only place that names their commits.
set -euo pipefail
die() { echo "submodule-pin: $*" >&2; exit 1; }
[[ $# -eq 1 || ($# -eq 2 && $2 == url) ]] || { echo "Usage: $0 NAME [url]" >&2; exit 2; }
root=$(cd "$(dirname "$0")/.." && pwd)
if [[ $# -eq 2 ]]; then
    git config -f "$root/.gitmodules" "submodule.$1.url" || die ".gitmodules has no address for $1"
    exit 0
fi
entry=$(git -C "$root" ls-files -s -- "$1") || die "$root is not a Git repository, so it has no pin for $1"
pin=$(sed -n 's/^160000 \([0-9a-f]\{40,64\}\) 0	.*/\1/p' <<< "$entry")
[[ -n $pin ]] || die "this repository pins no commit of $1 (git ls-files -s $1)"
echo "$pin"
