#!/bin/bash
# Build the Intel Big Sur database daemon's compatibility library and lookup probe into dist/apple-lsd/db, next to the daemon
# and its system job from the extracted Big Sur root (default media/lsd-probe/out/20G1443__MacOS). just vm-test and just
# vm-stage run it when it is out of date and stage the result in stage/apple-lsd (harness/vm/vm-current.sh).
set -euo pipefail
cd "$(dirname "$0")/../.."
here=harness/shims
root=${1:-media/lsd-probe/out/20G1443__MacOS}
out=dist/apple-lsd/db
rm -rf "$out"
mkdir -p "$out"
flags=(-arch x86_64 -mmacosx-version-min=11.0 "-Wl,-no_fixup_chains" -Wall -Wextra -Werror)
clang "${flags[@]}" -framework Foundation -framework CoreServices "$here/apple-db-query.m" -o "$out/apple-db-query"
clang "${flags[@]}" -dynamiclib \
    -framework Foundation -framework CoreFoundation -install_name /usr/local/libexec/libapple-db-shim.dylib \
    "$here/apple-db-shim.m" -o "$out/libapple-db-shim.dylib"
for file in "$out/libapple-db-shim.dylib" "$out/apple-db-query"; do
    commands=$(otool -l "$file")
    [[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
done
lipo "$root/usr/libexec/lsd" -thin x86_64 -output "$out/lsd"
install -m 0644 "$root/System/Library/LaunchDaemons/com.apple.lsd.plist" "$out/"
