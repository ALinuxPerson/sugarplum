#!/usr/bin/env bash
# Build the libraries that only the Finder prefix gets, from ../src into OUT/finder: the Finder variant of the eligibility
# overlay, and the crash tracer that also compares Finder's initializer page. Needs no Apple files.
set -euo pipefail
[[ $# -eq 1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../build-lib.sh
. "$here/../build-lib.sh"
out=$(compat_out "$1")/finder
src=$here/../src
rm -rf "$out"
mkdir -p "$out"
eligibility=$out/libsystem_eligibility.dylib
clang -arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -L"$(xcrun --show-sdk-path)/usr/lib/system" \
    -Wl,-dead_strip_dylibs,-no_fixup_chains \
    -install_name /usr/lib/system/libsystem_eligibility.dylib \
    -compatibility_version 1.0.0 -current_version 286.60.23 \
    "$src"/{libsystem_eligibility_compat,finder_xpc,finder_freadlink}.c -o "$eligibility"
nm -gU "$eligibility" | grep ' T _xpc_array_create_empty$'
nm -gU "$eligibility" | grep ' T _freadlink$'
trace=$out/libfinder-page-trace.dylib
clang -arch x86_64 -mmacosx-version-min=11.0 -dynamiclib -DAQUA_FINDER_PAGE_CHECK \
    -Wl,-no_fixup_chains,-not_for_dyld_shared_cache -install_name @rpath/libfinder-page-trace.dylib \
    "$src"/crash_trace.c -o "$trace"
compat_check_fixups "$eligibility" "$trace"
