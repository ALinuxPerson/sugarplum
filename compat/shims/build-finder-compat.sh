#!/usr/bin/env bash
# Build the Finder-only eligibility overlay without changing the paired controls.
set -euo pipefail
cd "$(dirname "$0")/../.."
src=compat/src
probes=harness/probes
out=dist/overlays/finder/libsystem_eligibility.dylib
mkdir -p "$(dirname "$out")"
clang -arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -L"$(xcrun --show-sdk-path)/usr/lib/system" \
    -Wl,-dead_strip_dylibs,-no_fixup_chains \
    -install_name /usr/lib/system/libsystem_eligibility.dylib \
    -compatibility_version 1.0.0 -current_version 286.60.23 \
    "$src"/{libsystem_eligibility_compat,finder_xpc,finder_freadlink}.c -o "$out"
load_commands=$(otool -l "$out")
[[ $load_commands == *LC_DYLD_INFO_ONLY* && $load_commands != *LC_DYLD_CHAINED_FIXUPS* ]]
nm -gU "$out" | grep ' T _xpc_array_create_empty$'
nm -gU "$out" | grep ' T _freadlink$'
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains \
    "$probes"/finder_freadlink_probe.c -o dist/overlays/finder/freadlink-probe
trace=dist/overlays/finder/libfinder-page-trace.dylib
clang -arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -DAQUA_FINDER_PAGE_CHECK \
    -Wl,-no_fixup_chains,-not_for_dyld_shared_cache -install_name @rpath/libfinder-page-trace.dylib \
    "$src"/crash_trace.c -o "$trace"
load_commands=$(otool -l "$trace")
[[ $load_commands == *LC_DYLD_INFO_ONLY* && $load_commands != *LC_DYLD_CHAINED_FIXUPS* ]]
services=dist/overlays/finder/finder-services-probe
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains \
    "$probes"/finder_services_probe.c -framework IOKit -o "$services"
load_commands=$(otool -l "$services")
[[ $load_commands == *LC_DYLD_INFO_ONLY* && $load_commands != *LC_DYLD_CHAINED_FIXUPS* ]]
