#!/usr/bin/env bash
set -Eeuo pipefail

script_dir=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$script_dir/.." && pwd)
tarball="$project_root/dist/darling-24865bfc2675-x86_64-debian13.tar.zst"
src_dir="$script_dir/src"
overlay_dir=${SUGARPLUM_BUILD_OVERLAY_DIR:-"$project_root/dist/overlays"}

clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
ld_bin=/Library/Developer/CommandLineTools/usr/bin/ld
install_name_tool_bin=/Library/Developer/CommandLineTools/usr/bin/install_name_tool
otool_bin=/Library/Developer/CommandLineTools/usr/bin/otool
dyldinfo_bin=/Library/Developer/CommandLineTools/usr/bin/dyld_info
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

export TMPDIR=/tmp

sys_out="$overlay_dir/usr/lib/system/libsystem_eligibility.dylib"
crash_out="$overlay_dir/usr/lib/libdarling_crash_trace.dylib"
sysver_out="$overlay_dir/System/Library/CoreServices/SystemVersion.plist"
metadata_out="$overlay_dir/usr/lib/libaqua-app-metadata-test.dylib"
sky_dir="$overlay_dir/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A"
sky_stock="$sky_dir/SkyLightStock"
sky_out="$sky_dir/SkyLight"

mkdir -p "$(dirname "$sys_out")" "$(dirname "$crash_out")" "$(dirname "$sysver_out")" "$sky_dir"

stock_rel="usr/local/libexec/darling/System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight"
tmp_extract=$(mktemp -d /tmp/sugarplum-skylight-stock.XXXXXX)
# Kept between runs (gitignored `target/`) so cargo builds incrementally.
rust_target="$project_root/target/overlays"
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

build_sky() {
    "$clang_bin" \
        -arch x86_64 \
        -mmacosx-version-min=11.0 \
        -isysroot "$sdk_dir" \
        -dynamiclib \
        -Wl,-no_fixup_chains \
        -Wl,-reexport_library,"$sky_stock" \
        -framework CoreFoundation \
        -framework CoreGraphics \
        -lobjc \
        -install_name /System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight \
        -compatibility_version 64.0.0 \
        -current_version 600.0.0 \
        "$@"
}

rust_build() {
    (
        cd "$project_root"
        export MACOSX_DEPLOYMENT_TARGET=11.0 SDKROOT="$sdk_dir"
        export CARGO_TARGET_DIR="$rust_target"
        # A GNU ar earlier in PATH writes archives that Apple's linker rejects.
        export AR=/Library/Developer/CommandLineTools/usr/bin/ar
        export RANLIB=/Library/Developer/CommandLineTools/usr/bin/ranlib
        export CARGO_PROFILE_RELEASE_PANIC=abort
        cargo rustc --locked --release --target x86_64-apple-darwin "$@"
    )
}

# SkyLight must export exactly these symbols, one "nm type, name" pair a line:
# T is a function and S is data. The linker takes the names from this list, and
# the diff catches a missing export or a changed type.
sky_exports="$project_root/crates/skylight-ffi/exports.txt"
awk '{print $2}' "$sky_exports" > "$tmp_extract/skylight-export-names"
rust_build -p sugarplum-skylight-ffi
build_sky "$project_root/crates/skylight-ffi/src/constant_exports.c" -Wl,-dead_strip \
    -Wl,-exported_symbols_list,"$tmp_extract/skylight-export-names" \
    -Wl,-force_load,"$rust_target/x86_64-apple-darwin/release/libsugarplum_skylight_ffi.a" \
    -o "$sky_out"
/Library/Developer/CommandLineTools/usr/bin/nm -gU "$sky_out" | awk '{print $2, $3}' | LC_ALL=C sort |
    diff -u "$sky_exports" -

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

# The layer readback library (crates/layer-readback), inserted into apps that run on Apple's SkyLight (goal 27): it
# interposes exactly the symbols of crates/layer-readback/interposed.txt. Rust holds the readback, the C shim the table.
readback_out="$overlay_dir/usr/lib/libsugarplum-layer-readback.dylib"
readback_exports="$project_root/crates/layer-readback/exports.txt"
awk '{print $2}' "$readback_exports" > "$tmp_extract/readback-export-names"
rust_build -p sugarplum-layer-readback --crate-type staticlib
"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -dynamiclib \
    -Wl,-no_fixup_chains \
    -Wl,-not_for_dyld_shared_cache \
    -Wl,-undefined,dynamic_lookup \
    -Wl,-dead_strip \
    -Wl,-exported_symbols_list,"$tmp_extract/readback-export-names" \
    -Wl,-force_load,"$rust_target/x86_64-apple-darwin/release/libsugarplum_layer_readback.a" \
    -framework CoreFoundation \
    -framework CoreGraphics \
    -lobjc \
    -install_name /usr/lib/libsugarplum-layer-readback.dylib \
    -o "$readback_out" \
    "$src_dir/layer_readback.c"
/Library/Developer/CommandLineTools/usr/bin/nm -gU "$readback_out" | awk '{print $2, $3}' | LC_ALL=C sort |
    diff -u "$readback_exports" -
# The interpose table has exactly the listed replacees, and the dylib needs no other SkyLight symbol.
interposed=$(grep -v '^#' "$project_root/crates/layer-readback/interposed.txt" | sed 's/:.*//' | LC_ALL=C sort)
/Library/Developer/CommandLineTools/usr/bin/nm -u "$readback_out" | awk '$1 ~ /^_(SLS|CGS)/ {print substr($1, 2)}' | LC_ALL=C sort |
    diff -u <(printf '%s\n' "$interposed") -
# Each of them is a weak import, so that a process that inherits the insert and never loads SkyLight still launches (the
# non-weak flat-namespace bind of an absent symbol fails the launch). `nm -m` says "weak external" for those, and the
# list has no other kind.
weak_imports=$(/Library/Developer/CommandLineTools/usr/bin/nm -m -u "$readback_out" | grep -E ' _(SLS|CGS)' | grep -c 'weak external' || true)
all_imports=$(/Library/Developer/CommandLineTools/usr/bin/nm -m -u "$readback_out" | grep -cE ' _(SLS|CGS)' || true)
[[ $weak_imports -eq $(printf '%s\n' "$interposed" | wc -l) && $weak_imports -eq $all_imports ]] ||
    { echo "the readback library's SkyLight imports are not all weak imports ($weak_imports weak of $all_imports)" >&2; exit 1; }
tuples=$(/Library/Developer/CommandLineTools/usr/bin/otool -l "$readback_out" | awk '/sectname __interpose/{f=1} f&&/ size /{print strtonum($2); exit}')
[[ $((tuples / 16)) -eq $(printf '%s\n' "$interposed" | wc -l) ]] || { echo "the interpose table does not have one tuple per listed symbol" >&2; exit 1; }
readback_commands=$(/Library/Developer/CommandLineTools/usr/bin/otool -l "$readback_out")
[[ $readback_commands == *LC_DYLD_INFO_ONLY* && $readback_commands != *LC_DYLD_CHAINED_FIXUPS* ]] || { echo "the readback library has the wrong fixup load commands" >&2; exit 1; }

# Startup metadata probe inserted into Calculator and TextEdit after the crash tracer (docs/archive/checkpoints.md, checkpoint 36).
"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -O2 \
    -dynamiclib \
    -Wl,-no_fixup_chains \
    -Wl,-not_for_dyld_shared_cache \
    -framework CoreFoundation \
    -install_name /usr/lib/libaqua-app-metadata-test.dylib \
    -o "$metadata_out" \
    "$src_dir/app_startup_metadata_probe.c"

# Two-process Mach memory-entry probe, a plain executable run by `just vm-test memory-entry` (staged by harness/vm/vm-stage.sh).
probe_out="$overlay_dir/probes/memory-entry-probe"
mkdir -p "$(dirname "$probe_out")"
"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -O2 \
    -Wall \
    -Wl,-no_fixup_chains \
    -o "$probe_out" \
    "$src_dir/memory_entry_probe.c"

# The test client for Apple's SkyLight (docs/roadmap-backlog.md, goal 27): dlopens SkyLight, links no framework.
client_out="$overlay_dir/probes/skylight-client-probe"
"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -O2 \
    -Wall \
    -Wl,-no_fixup_chains \
    -o "$client_out" \
    "$project_root/harness/tools/skylight-client-probe.c"

# The Mach relay, a launchd job inside Darling (crates/mach-relay). It links libSystem only.
relay_out="$overlay_dir/relay/sugarplum-mach-relay"
mkdir -p "$(dirname "$relay_out")"
rust_build -p sugarplum-mach-relay --bin sugarplum-mach-relay -- -C link-arg=-Wl,-no_fixup_chains
install -m 0755 "$rust_target/x86_64-apple-darwin/release/sugarplum-mach-relay" "$relay_out"

install -m 0644 "$src_dir/SystemVersion.plist" "$sysver_out"

echo "=== Verification: load commands ==="
check_bins=("$sys_out" "$sky_out" "$metadata_out" "$probe_out" "$client_out" "$relay_out")
if [[ -f "$crash_out" ]]; then
    check_bins+=("$crash_out")
fi
for bin in "${check_bins[@]}"; do
    echo "--- $bin ---"
    "$otool_bin" -L "$bin"
    load_commands=$("$otool_bin" -l "$bin")
    if grep -q LC_DYLD_CHAINED_FIXUPS <<< "$load_commands"; then
        echo "ERROR: LC_DYLD_CHAINED_FIXUPS present in $bin" >&2
        exit 1
    fi
    grep -q LC_DYLD_INFO_ONLY <<< "$load_commands" || {
        echo "ERROR: LC_DYLD_INFO_ONLY missing in $bin" >&2
        exit 1
    }
done

# Method-only objc2 bindings must still work in clients without GUI frameworks.
sky_links=$("$otool_bin" -L "$sky_out")
if [[ $sky_links != *"/CoreGraphics.framework/"* ||
      $sky_links == *"/AppKit.framework/"* || $sky_links == *"/QuartzCore.framework/"* ]]; then
    echo "ERROR: SkyLight must link CoreGraphics and discover AppKit and QuartzCore at runtime" >&2
    exit 1
fi

# The relay must start in a prefix with no Big Sur framework loaded.
relay_links=$("$otool_bin" -L "$relay_out")
if grep -qE '\.framework/|libobjc' <<< "$relay_links"; then
    echo "ERROR: the relay links a framework: $relay_links" >&2
    exit 1
fi

echo "=== Verification: export counts ==="
"$dyldinfo_bin" -exports "$sys_out" | grep -cE '^\s*(0x|\[re-export\])'
"$dyldinfo_bin" -exports "$sky_out" | grep -cE '^\s*(0x|\[re-export\])'
