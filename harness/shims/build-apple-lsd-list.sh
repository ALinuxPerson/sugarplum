#!/bin/bash
# Cross-build the read-only session probe on the Mac and stage only in the experiment.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=$(mktemp -d)
trap 'rm -f "$out/apple-lsd-list"; rmdir "$out"' EXIT
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -Wall -Wextra -Werror \
    -fblocks "$here/apple-lsd-list.c" -o "$out/apple-lsd-list"
commands=$(otool -l "$out/apple-lsd-list")
[[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
"$here/../vm/vm-scp.sh" "$out/apple-lsd-list" vm:aqua4darling-work/stage/apple-lsd/
