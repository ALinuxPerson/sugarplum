#!/bin/bash
# Stage the Intel Big Sur database daemon, system job, compatibility library and lookup probe.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=${1:?Supply the extracted Big Sur root containing usr and System}
out=$(mktemp -d)
trap 'rm -f "$out/lsd" "$out/apple-db-query" "$out/libapple-db-shim.dylib"; rmdir "$out"' EXIT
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
"$here/../vm/vm-scp.sh" "$out/lsd" "$out/apple-db-query" "$out/libapple-db-shim.dylib" \
    "$root/System/Library/LaunchDaemons/com.apple.lsd.plist" vm:aqua4darling-work/stage/apple-lsd/
