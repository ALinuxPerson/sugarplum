#!/bin/bash
# Build the shims of Big Sur's two system IconServices jobs into OUT/icons, next to the jobs, their binaries and their
# profiles from ROOT, the extracted Big Sur files.
set -euo pipefail
[[ $# -eq 2 ]] || { echo "Usage: $0 ROOT OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../build-lib.sh
. "$here/../build-lib.sh"
root=$(compat_root "$1")
out=$(compat_out "$2")/icons
rm -rf "$out"
mkdir -p "$out"
for part in shim cache; do
    lib=libapple-icons-$part.dylib
    clang -arch x86_64 -mmacosx-version-min=11.0 -Wl,-no_fixup_chains -dynamiclib \
        -install_name "/usr/local/libexec/$lib" -Wall -Wextra -Werror \
        "$here/apple-icons-$part.c" -o "$out/$lib"
    compat_check_fixups "$out/$lib"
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
