#!/bin/bash
# Build the process manager artifacts from local Big Sur media and stage them on the development VM.
set -euo pipefail
cd "$(dirname "$0")/../.."
daemon=System/Library/CoreServices/launchservicesd
root=media/20G1443/root
# Earlier media extractions kept the daemon in the checkpoint 73 probe tree.
if [[ ! -f $root/$daemon ]]; then root=media/lsd-probe/out/20G1443__MacOS; fi
if [[ ! -f $root/$daemon ]]; then
    root=media/20G1443/launchservices/20G1443__MacOS
    if [[ ! -f $root/$daemon ]]; then harness/tools/extract-finder-icons.sh --launchservicesd; fi
fi
out=$(mktemp -d)
trap 'rm -f "$out"/{RunningBoard,launchservicesd,libapple-lsd-shim.dylib,libapple-dock-prefs-shim.dylib,sugarplum-runningboardd}; rmdir "$out"' EXIT
lipo "$root/$daemon" -thin x86_64 -output "$out/launchservicesd"
echo "130d88446c9c62f549bb8ddea2bef13dd40402e80e1ffb5eea62f851ca562833  $out/launchservicesd" | shasum -a 256 -c -
flags=(-arch x86_64 -mmacosx-version-min=11.0 "-Wl,-no_fixup_chains" -dynamiclib -Wall -Wextra -Werror)
# The daemon links RunningBoard without importing symbols. Its real implementation
# requires launchd SPI missing from this Darling build (checkpoint 73).
clang "${flags[@]}" -install_name /System/Library/PrivateFrameworks/RunningBoard.framework/Versions/A/RunningBoard \
    -compatibility_version 1.0.0 -current_version 505.100.9 -x c /dev/null -o "$out/RunningBoard"
clang "${flags[@]}" -fblocks -install_name /usr/local/libexec/libapple-lsd-shim.dylib \
    harness/shims/apple-lsd-shim.c -lbsm -o "$out/libapple-lsd-shim.dylib"
clang "${flags[@]}" -install_name /usr/local/libexec/libapple-dock-prefs-shim.dylib \
    harness/shims/apple-dock-prefs-shim.c -lbsm -o "$out/libapple-dock-prefs-shim.dylib"
clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -fblocks \
    -Wall -Wextra -Werror -framework Foundation -framework CoreFoundation \
    harness/shims/sugarplum-runningboardd.m -o "$out/sugarplum-runningboardd"
sky=dist/overlays/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight
[[ -s $sky ]] || { echo 'Run just build-overlays first' >&2; exit 1; }
for file in "$out/RunningBoard" "$out/libapple-lsd-shim.dylib" "$out/libapple-dock-prefs-shim.dylib" "$out/sugarplum-runningboardd" "$sky"; do
    commands=$(otool -l "$file")
    [[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
done
symbols=$(nm -gU "$sky")
grep -q ' T __SLPSSetFrontProcessWithOptions$' <<< "$symbols"
harness/vm/vm-ssh.sh 'mkdir -p ~/sugarplum-work/stage/apple-lsd'
harness/vm/vm-scp.sh "$out/launchservicesd" "$out/RunningBoard" "$out/libapple-lsd-shim.dylib" "$out/libapple-dock-prefs-shim.dylib" "$out/sugarplum-runningboardd" "$sky" vm:sugarplum-work/stage/apple-lsd/
