#!/bin/bash
# Build the shims of Big Sur's two system IconServices jobs into dist/apple-lsd/icons, next to the jobs, their binaries and
# their profiles from the extracted Big Sur root (default media/icons/out/20G1443__MacOS). just vm-test and just vm-stage run
# it when it is out of date and stage the result in stage/apple-lsd (harness/vm/vm-current.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."
here=harness/shims
root=${1:-media/icons/out/20G1443__MacOS}
out=dist/apple-lsd/icons
rm -rf "$out"
mkdir -p "$out"
for part in shim cache; do
    lib=libapple-icons-$part.dylib
    clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -dynamiclib \
        -install_name "/usr/local/libexec/$lib" -Wall -Wextra -Werror \
        "$here/apple-icons-$part.c" -o "$out/$lib"
    commands=$(otool -l "$out/$lib")
    [[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
done
profiles=$root/System/Library/Sandbox/Profiles
files=("$profiles/system.sb")
for name in iconservicesagent iconservicesd; do
    lipo "$root/System/Library/CoreServices/$name" -thin x86_64 -output "$out/$name"
    jobs=LaunchDaemons
    if [[ $name == iconservicesagent ]]; then jobs=LaunchAgents; fi
    files+=("$profiles/com.apple.$name.sb" "$root/System/Library/$jobs/com.apple.iconservices.$name.plist")
done
install -m 0644 "${files[@]}" "$out/"
