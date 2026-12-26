#!/bin/bash
# Build the process manager artifacts into OUT/lsd: our shims and RunningBoard stand-ins, next to launchservicesd from ROOT,
# the extracted Big Sur files.
set -euo pipefail
[[ $# -eq 2 ]] || { echo "Usage: $0 ROOT OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../build-lib.sh
. "$here/../build-lib.sh"
root=$(compat_root "$1")
out=$(compat_out "$2")/lsd
rm -rf "$out"
mkdir -p "$out"
lipo "$root/System/Library/CoreServices/launchservicesd" -thin x86_64 -output "$out/launchservicesd"
echo "130d88446c9c62f549bb8ddea2bef13dd40402e80e1ffb5eea62f851ca562833  $out/launchservicesd" | shasum -a 256 -c -
flags=(-arch x86_64 -mmacosx-version-min=11.0 "-Wl,-no_fixup_chains" -dynamiclib -Wall -Wextra -Werror)
# The daemon links RunningBoard without importing symbols. Its real implementation
# requires launchd SPI missing from this Darling build (checkpoint 73).
clang "${flags[@]}" -install_name /System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A/RunningBoard \
    -compatibility_version 1.0.0 -current_version 505.100.9 -x c /dev/null -o "$out/RunningBoard"
clang "${flags[@]}" -fblocks -install_name /usr/local/libexec/libapple-lsd-shim.dylib \
    "$here/apple-lsd-shim.c" -lbsm -o "$out/libapple-lsd-shim.dylib"
clang "${flags[@]}" -install_name /usr/local/libexec/libapple-dock-prefs-shim.dylib \
    "$here/apple-dock-prefs-shim.c" -lbsm -o "$out/libapple-dock-prefs-shim.dylib"
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -fblocks \
    -Wall -Wextra -Werror -framework Foundation -framework CoreFoundation \
    "$here/sugarplum-runningboardd.m" -o "$out/sugarplum-runningboardd"
compat_check_fixups "$out/RunningBoard" "$out/libapple-lsd-shim.dylib" "$out/libapple-dock-prefs-shim.dylib" "$out/sugarplum-runningboardd"
