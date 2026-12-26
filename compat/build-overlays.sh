#!/usr/bin/env bash
# Build the overlay libraries that go into every prefix from src/ into OUT/System and OUT/usr, laid out as in the prefix.
# Needs no Apple files.
set -Eeuo pipefail

[[ $# -eq 1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
script_dir=$(cd "$(dirname "$0")" && pwd)
src_dir="$script_dir/src"
# shellcheck source-path=SCRIPTDIR source=build-lib.sh
. "$script_dir/build-lib.sh"
overlay_dir=$(compat_out "$1")

clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
ld_bin=/Library/Developer/CommandLineTools/usr/bin/ld
otool_bin=/Library/Developer/CommandLineTools/usr/bin/otool
dyldinfo_bin=/Library/Developer/CommandLineTools/usr/bin/dyld_info
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

export TMPDIR=/tmp

sys_out="$overlay_dir/usr/lib/system/libsystem_eligibility.dylib"
crash_out="$overlay_dir/usr/lib/libdarling_crash_trace.dylib"
sysver_out="$overlay_dir/System/Library/CoreServices/SystemVersion.plist"
metadata_out="$overlay_dir/usr/lib/libaqua-app-metadata-test.dylib"
preference_out="$overlay_dir/usr/lib/libsugarplum-preference-access.dylib"

# A library that is no longer built must not stay behind: everything in System and usr goes into the prefixes.
rm -rf "${overlay_dir:?}"/{System,usr}
mkdir -p "$(dirname "$sys_out")" "$(dirname "$crash_out")" "$(dirname "$sysver_out")"

tmp_dir=$(mktemp -d /tmp/sugarplum-overlays.XXXXXX)
trap 'rm -rf "$tmp_dir"' EXIT

"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -c \
    -o "$tmp_dir/libsystem_eligibility_compat.o" \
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
    "$tmp_dir/libsystem_eligibility_compat.o"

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

# Lets the apps that run on Apple's SkyLight read HIToolbox's preferences, for the keyboard layout.
"$clang_bin" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -O2 \
    -Wall \
    -dynamiclib \
    -Wl,-no_fixup_chains \
    -Wl,-not_for_dyld_shared_cache \
    -install_name /usr/lib/libsugarplum-preference-access.dylib \
    -o "$preference_out" \
    "$src_dir/preference_access.c" \
    -lbsm
# sandbox_check and sandbox_check_by_audit_token, and nothing else. The load commands are checked with the others' below.
preference_tuples=$("$otool_bin" -l "$preference_out" | awk '/sectname __interpose/{f=1} f&&/ size /{print strtonum($2); exit}')
[[ $preference_tuples -eq 32 ]] || compat_die "the preference access library's interpose table does not have two tuples"

# Startup metadata probe inserted into Calculator and TextEdit after the crash tracer (checkpoint 36).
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

install -m 0644 "$src_dir/SystemVersion.plist" "$sysver_out"

echo "=== Verification: load commands ==="
for bin in "$sys_out" "$preference_out" "$metadata_out" "$crash_out"; do
    echo "--- $bin ---"
    "$otool_bin" -L "$bin"
    compat_check_fixups "$bin"
done

echo "=== Verification: export count ==="
"$dyldinfo_bin" -exports "$sys_out" | grep -cE '^\s*(0x|\[re-export\])'
