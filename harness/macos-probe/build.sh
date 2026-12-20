#!/bin/bash
# Builds the macOS debug probe on the Mac with Apple's tools (x86_64, macOS 11 deployment target,
# no chained fixups so Darling's dyld can load it later, ad-hoc signed), the same way as
# overlays/build-compat-overlays.sh:
#   dist/macos-probe/libsugarplum-trace.dylib   SkyLight call tracer (DYLD_INSERT_LIBRARIES)
#   dist/macos-probe/SugarplumProbe.app         the probe app (socket server)
#   dist/macos-probe/probectl.py, launch.sh, tcc.sh   copied next to them for deploy.sh
# Then checks that LC_DYLD_INFO_ONLY is present and LC_DYLD_CHAINED_FIXUPS is absent.
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$here/../.." && pwd)
out=${SUGARPLUM_BUILD_PROBE_DIR:-"$project_root/dist/macos-probe"}

clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
otool_bin=/Library/Developer/CommandLineTools/usr/bin/otool
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk
private_fw="$sdk_dir/System/Library/PrivateFrameworks"
export TMPDIR=/tmp

common=(-arch x86_64 -mmacosx-version-min=11.0 -isysroot "$sdk_dir" -O2 -g -Wall -Wextra
    -Wno-unused-parameter "-Wl,-no_fixup_chains")

rm -rf "$out"
mkdir -p "$out"

echo "=== libsugarplum-trace.dylib ==="
"$clang_bin" "${common[@]}" -dynamiclib -install_name @rpath/libsugarplum-trace.dylib \
    -F"$private_fw" -framework SkyLight -framework CoreFoundation -framework CoreGraphics \
    -o "$out/libsugarplum-trace.dylib" "$here"/trace/*.c
codesign -f -s - "$out/libsugarplum-trace.dylib"

echo "=== SugarplumProbe.app ==="
app="$out/SugarplumProbe.app"
mkdir -p "$app/Contents/MacOS"
cp "$here/app/Info.plist" "$app/Contents/Info.plist"
"$clang_bin" "${common[@]}" -fobjc-arc \
    -F"$private_fw" -framework SkyLight -framework AppKit -framework Foundation \
    -framework CoreGraphics -framework ImageIO -framework ApplicationServices \
    -o "$app/Contents/MacOS/SugarplumProbe" "$here"/app/*.m
codesign -f -s - --identifier org.sugarplum.probe "$app"

install -m 0755 "$here/probectl.py" "$here/launch.sh" "$here/tcc.sh" "$out/"

echo "=== Verification: load commands ==="
for bin in "$out/libsugarplum-trace.dylib" "$app/Contents/MacOS/SugarplumProbe"; do
    echo "--- $bin ---"
    "$otool_bin" -L "$bin"
    load_commands=$("$otool_bin" -l "$bin")
    if grep -q LC_DYLD_CHAINED_FIXUPS <<<"$load_commands"; then
        echo "ERROR: LC_DYLD_CHAINED_FIXUPS present in $bin" >&2
        exit 1
    fi
    grep -q LC_DYLD_INFO_ONLY <<<"$load_commands" || {
        echo "ERROR: LC_DYLD_INFO_ONLY missing in $bin" >&2
        exit 1
    }
    echo "LC_DYLD_INFO_ONLY present, LC_DYLD_CHAINED_FIXUPS absent"
    "$otool_bin" -l "$bin" | awk '/LC_BUILD_VERSION/{f=1} f&&/minos|platform/{print} /LC_SOURCE_VERSION/{f=0}' | head -2
done
echo "=== interpose entries in the tracer ==="
nm -arch x86_64 -u "$out/libsugarplum-trace.dylib" | grep -c "^_SL" || true
echo "built into $out"
