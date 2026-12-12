#!/usr/bin/env bash
# Build the Finder-only eligibility overlay without changing the paired controls.
set -euo pipefail
cd "$(dirname "$0")/../dist/experiments/big-sur-cache"
out=overlays/finder/libsystem_eligibility.dylib
mkdir -p "$(dirname "$out")"
clang -arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -L"$(xcrun --show-sdk-path)/usr/lib/system" \
    -Wl,-dead_strip_dylibs,-no_fixup_chains \
    -install_name /usr/lib/system/libsystem_eligibility.dylib \
    -compatibility_version 1.0.0 -current_version 286.60.23 \
    overlays-src/{libsystem_eligibility_compat,finder_xpc,finder_freadlink}.c -o "$out"
load_commands=$(otool -l "$out")
[[ $load_commands == *LC_DYLD_INFO_ONLY* && $load_commands != *LC_DYLD_CHAINED_FIXUPS* ]]
nm -gU "$out" | grep ' T _xpc_array_create_empty$'
nm -gU "$out" | grep ' T _freadlink$'
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains \
    overlays-src/finder_freadlink_probe.c -o overlays/finder/freadlink-probe
