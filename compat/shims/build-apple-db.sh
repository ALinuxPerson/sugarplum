#!/bin/bash
# Build the Intel Big Sur database daemon's compatibility library and lookup probe into OUT/db, next to the daemon and its
# system job from ROOT, the extracted Big Sur files.
set -euo pipefail
[[ $# -eq 2 ]] || { echo "Usage: $0 ROOT OUT" >&2; exit 2; }
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source-path=SCRIPTDIR source=../build-lib.sh
. "$here/../build-lib.sh"
root=$(compat_root "$1")
out=$(compat_out "$2")/db
rm -rf "$out"
mkdir -p "$out"
flags=(-arch x86_64 -mmacosx-version-min=11.0 "-Wl,-no_fixup_chains" -Wall -Wextra -Werror)
clang "${flags[@]}" -framework Foundation -framework CoreServices "$here/apple-db-query.m" -o "$out/apple-db-query"
clang "${flags[@]}" -dynamiclib \
    -framework Foundation -framework CoreFoundation -install_name /usr/local/libexec/libapple-db-shim.dylib \
    "$here/apple-db-shim.m" -o "$out/libapple-db-shim.dylib"
compat_check_fixups "$out/libapple-db-shim.dylib" "$out/apple-db-query"
lipo "$root/usr/libexec/lsd" -thin x86_64 -output "$out/lsd"
install -m 0644 "$root/System/Library/LaunchDaemons/com.apple.lsd.plist" "$out/"
