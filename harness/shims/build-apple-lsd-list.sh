#!/bin/bash
# Cross-build the read-only session probe on the Mac into dist/apple-lsd/list. just vm-test and just vm-stage run it when it is
# out of date and stage the result in stage/apple-lsd (harness/vm/vm-current.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."
out=dist/apple-lsd/list
rm -rf "$out"
mkdir -p "$out"
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -Wall -Wextra -Werror \
    -fblocks harness/shims/apple-lsd-list.c -o "$out/apple-lsd-list"
commands=$(otool -l "$out/apple-lsd-list")
[[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
