#!/bin/bash
# Cross-build the read-only session probe on the Mac into OUT/list. Needs no Apple files.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../build-lib.sh
. "$here/../build-lib.sh"
out=$(compat_out "$1")/list
rm -rf "$out"
mkdir -p "$out"
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -Wall -Wextra -Werror \
    -fblocks "$here/apple-lsd-list.c" -o "$out/apple-lsd-list"
compat_check_fixups "$out/apple-lsd-list"
