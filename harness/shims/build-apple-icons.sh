#!/bin/bash
# Stage Big Sur's two system IconServices jobs for the isolated DRM comparison.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=${1:?Supply the extracted Big Sur root containing System/Library}
out=$(mktemp -d)
trap 'rm -f "$out/iconservicesagent" "$out/iconservicesd" "$out/libapple-icons-shim.dylib" "$out/libapple-icons-cache.dylib"; rmdir "$out"' EXIT
for part in shim cache; do
    lib=libapple-icons-$part.dylib
    clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -dynamiclib \
        -install_name "/usr/local/libexec/$lib" -Wall -Wextra -Werror \
        "$here/apple-icons-$part.c" -o "$out/$lib"
    commands=$(otool -l "$out/$lib")
    [[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
done
profiles=$root/System/Library/Sandbox/Profiles
files=("$out/libapple-icons-shim.dylib" "$out/libapple-icons-cache.dylib" "$profiles/system.sb")
for name in iconservicesagent iconservicesd; do
    lipo "$root/System/Library/CoreServices/$name" -thin x86_64 -output "$out/$name"
    jobs=LaunchDaemons
    if [[ $name == iconservicesagent ]]; then jobs=LaunchAgents; fi
    files+=("$out/$name" "$profiles/com.apple.$name.sb" "$root/System/Library/$jobs/com.apple.iconservices.$name.plist")
done
"$here/../vm/vm-scp.sh" "${files[@]}" vm:aqua4darling-work/stage/apple-lsd/
