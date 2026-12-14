#!/usr/bin/env bash
# Build and stage only the isolated Apple WindowServer spike, after just vm-stage.
set -euo pipefail
cd "$(dirname "$0")/../.."
server=media/20G1443/root/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer
trace=dist/overlays/windowserver-trace.dylib
client=dist/overlays/windowserver-client-probe
sdk=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk
mkdir -p dist/overlays
/Library/Developer/CommandLineTools/usr/bin/clang -arch x86_64 -mmacosx-version-min=11.0 \
    -isysroot "$sdk" -dynamiclib -Wall -Wextra -Werror \
    -Wl,-no_fixup_chains -Wl,-not_for_dyld_shared_cache -framework IOKit \
    -F"$sdk/System/Library/PrivateFrameworks" \
    -framework GPUWrangler -framework CoreFoundation -framework Security \
    -install_name /usr/lib/windowserver-trace.dylib -o "$trace" harness/tools/windowserver-trace.c
/Library/Developer/CommandLineTools/usr/bin/clang -arch x86_64 -mmacosx-version-min=11.0 \
    -isysroot "$sdk" -Wl,-no_fixup_chains -Wall -Wextra -Werror -Wno-deprecated-declarations \
    -F"$sdk/System/Library/PrivateFrameworks" \
    -framework Foundation -framework CoreFoundation -framework CoreGraphics \
    -framework IOSurface -framework SkyLight \
    -o "$client" harness/tools/windowserver-client-probe.m
for artifact in "$trace" "$client"; do
    commands=$(otool -l "$artifact")
    [[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
done
harness/vm/vm-scp.sh "$server" "$trace" "$client" harness/tests/aqua-vm-apple-windowserver.sh vm:aqua4darling-work/stage/
