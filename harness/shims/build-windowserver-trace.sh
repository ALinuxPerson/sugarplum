#!/usr/bin/env bash
# Build and stage only the isolated Apple WindowServer spike, after just vm-stage.
set -euo pipefail
cd "$(dirname "$0")/../.."
server=media/20G1443/root/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer
trace=dist/overlays/windowserver-trace.dylib
mkdir -p dist/overlays
/Library/Developer/CommandLineTools/usr/bin/clang -arch x86_64 -mmacosx-version-min=11.0 \
    -isysroot /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk -dynamiclib \
    -Wl,-no_fixup_chains -Wl,-not_for_dyld_shared_cache -framework IOKit \
    -F/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/System/Library/PrivateFrameworks \
    -framework GPUWrangler -framework CoreFoundation \
    -install_name /usr/lib/windowserver-trace.dylib -o "$trace" harness/tools/windowserver-trace.c
commands=$(otool -l "$trace")
[[ $commands == *LC_DYLD_INFO_ONLY* && $commands != *LC_DYLD_CHAINED_FIXUPS* ]]
harness/vm/vm-scp.sh "$server" "$trace" harness/tests/aqua-vm-apple-windowserver.sh vm:aqua4darling-work/stage/
