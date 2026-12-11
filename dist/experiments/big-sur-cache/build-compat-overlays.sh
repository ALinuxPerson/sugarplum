#!/usr/bin/env bash
set -Eeuo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$script_dir/../../.." && pwd)
tarball="$project_root/dist/darling-24865bfc2675-x86_64-debian13.tar.zst"
src_dir="$script_dir/overlays-src"
overlay_dir="$script_dir/overlays"

clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
ld_bin=/Library/Developer/CommandLineTools/usr/bin/ld
install_name_tool_bin=/Library/Developer/CommandLineTools/usr/bin/install_name_tool
otool_bin=/Library/Developer/CommandLineTools/usr/bin/otool
dyldinfo_bin=/Library/Developer/CommandLineTools/usr/bin/dyld_info
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

export TMPDIR=/tmp

sys_out="$overlay_dir/usr/lib/system/libsystem_eligibility.dylib"
crash_out="$overlay_dir/usr/lib/libdarling_crash_trace.dylib"
lsd_out="$overlay_dir/System/Library/CoreServices/launchservicesd"
sysver_out="$overlay_dir/System/Library/CoreServices/SystemVersion.plist"
sky_dir="$overlay_dir/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A"
sky_stock="$sky_dir/SkyLightStock"
sky_out="$sky_dir/SkyLight"

mkdir -p "$(dirname "$sys_out")" "$(dirname "$crash_out")" "$(dirname "$lsd_out")" "$sky_dir"

stock_rel="usr/local/libexec/darling/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"
tmp_extract=$(mktemp -d /tmp/aqua4darling-skylight-stock.XXXXXX)
trap 'rm -rf "$tmp_extract"' EXIT
tar --zstd -xf "$tarball" -C "$tmp_extract" "$stock_rel"
cp -f "$tmp_extract/$stock_rel" "$sky_stock"
chmod 0755 "$sky_stock"
"$install_name_tool_bin" -id /System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLightStock "$sky_stock"

"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -c \
    -o "$tmp_extract/libsystem_eligibility_compat.o" \
    "$src_dir/libsystem_eligibility_compat.c"

"$ld_bin" \
    -dylib \
    -arch x86_64 \
    -platform_version macos 11.0 11.0 \
    -no_fixup_chains \
    -install_name /usr/lib/system/libsystem_eligibility.dylib \
    -compatibility_version 1.0.0 \
    -current_version 286.60.23 \
    -o "$sys_out" \
    "$tmp_extract/libsystem_eligibility_compat.o"

"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -dynamiclib \
    -Wl,-no_fixup_chains \
    -Wl,-reexport_library,"$sky_stock" \
    -framework CoreFoundation \
    -lobjc \
    -install_name /System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight \
    -compatibility_version 64.0.0 \
    -current_version 600.0.0 \
    -o "$sky_out" \
    "$src_dir/skylight_compat.c" "$src_dir/skylight_events.c" "$src_dir/wayland_appkit.m"

if [[ -f "$src_dir/crash_trace.c" ]]; then
    "$clang_bin" \
        -arch x86_64 \
        -mmacosx-version-min=11.0 \
        -isysroot "$sdk_dir" \
        -dynamiclib \
        -Wl,-no_fixup_chains \
        -Wl,-not_for_dyld_shared_cache \
        -install_name /usr/lib/libdarling_crash_trace.dylib \
        -o "$crash_out" \
        "$src_dir/crash_trace.c"
fi

"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -Wl,-no_fixup_chains \
    -Wall -Wextra -O2 \
    -o "$lsd_out" \
    "$src_dir/launchservicesd_compat.c"
chmod 0755 "$lsd_out"
install -m 0644 "$src_dir/SystemVersion.plist" "$sysver_out"

echo "=== Verification: load commands ==="
check_bins=("$sys_out" "$sky_out" "$lsd_out")
if [[ -f "$crash_out" ]]; then
    check_bins+=("$crash_out")
fi
for bin in "${check_bins[@]}"; do
    echo "--- $bin ---"
    "$otool_bin" -L "$bin"
    if "$otool_bin" -l "$bin" | grep -q LC_DYLD_CHAINED_FIXUPS; then
        echo "ERROR: LC_DYLD_CHAINED_FIXUPS present in $bin" >&2
        exit 1
    fi
    "$otool_bin" -l "$bin" | grep -q LC_DYLD_INFO_ONLY || {
        echo "ERROR: LC_DYLD_INFO_ONLY missing in $bin" >&2
        exit 1
    }
done

echo "=== Verification: launchservicesd undefined symbols ==="
/Library/Developer/CommandLineTools/usr/bin/nm -u "$lsd_out"

echo "=== Verification: export counts ==="
"$dyldinfo_bin" -exports "$sys_out" | grep -cE '^\s*(0x|\[re-export\])'
"$dyldinfo_bin" -exports "$sky_out" | grep -cE '^\s*(0x|\[re-export\])'
