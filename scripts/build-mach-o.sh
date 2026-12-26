#!/usr/bin/env bash
# Build the Mach-O files of our Rust code into OUT: libsugarplum-layer-readback.dylib (crates/layer-readback), which is
# inserted into the apps, and sugarplum-mach-relay (crates/mach-relay), a launchd job inside Darling. It checks their
# symbols, their libraries and that they have no chained fixups, which Darling's dyld cannot load.
set -Eeuo pipefail

[[ $# -eq 1 && -n $1 ]] || { echo "Usage: $0 OUT" >&2; exit 2; }
project_root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
out=$(cd "$1" && pwd)
readback_dir="$project_root/crates/layer-readback"
readback_out="$out/libsugarplum-layer-readback.dylib"
relay_out="$out/sugarplum-mach-relay"
rm -f "$readback_out" "$relay_out"

clt_bin=/Library/Developer/CommandLineTools/usr/bin
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk

export TMPDIR=/tmp
tmp_dir=$(mktemp -d /tmp/sugarplum-mach-o.XXXXXX)
trap 'rm -rf "$tmp_dir"' EXIT
# Kept between runs (gitignored `target/`) so cargo builds incrementally.
# The library's symbol table names the static library's path, so another directory gives a different file.
rust_target="$project_root/target/overlays"

rust_env() {
    (
        cd "$project_root"
        export MACOSX_DEPLOYMENT_TARGET=11.0 SDKROOT="$sdk_dir"
        export CARGO_TARGET_DIR="$rust_target"
        # A GNU ar earlier in PATH writes archives that Apple's linker rejects.
        export AR="$clt_bin/ar"
        export RANLIB="$clt_bin/ranlib"
        export CARGO_PROFILE_RELEASE_PANIC=abort
        "$@"
    )
}
# Cargo decides by mtime, so a source put back with an old mtime would leave the previous code in the output.
rust_env cargo clean --workspace --release --target x86_64-apple-darwin
rust_build() { rust_env cargo rustc --locked --release --target x86_64-apple-darwin "$@"; }

# The readback library, inserted into apps that run on Apple's SkyLight (goal 27): it interposes exactly the symbols of
# interposed.txt. Rust holds the readback, the C shim the table.
readback_exports="$readback_dir/exports.txt"
awk '{print $2}' "$readback_exports" > "$tmp_dir/readback-export-names"
rust_build -p sugarplum-layer-readback --crate-type staticlib
"$clt_bin/clang" \
    -arch x86_64 \
    -mmacosx-version-min=11.0 \
    -isysroot "$sdk_dir" \
    -dynamiclib \
    -Wl,-no_fixup_chains \
    -Wl,-not_for_dyld_shared_cache \
    -Wl,-undefined,dynamic_lookup \
    -Wl,-dead_strip \
    -Wl,-exported_symbols_list,"$tmp_dir/readback-export-names" \
    -Wl,-force_load,"$rust_target/x86_64-apple-darwin/release/libsugarplum_layer_readback.a" \
    -framework CoreFoundation \
    -framework CoreGraphics \
    -lobjc \
    -install_name /usr/lib/libsugarplum-layer-readback.dylib \
    -o "$readback_out" \
    "$readback_dir/layer_readback.c"
"$clt_bin/nm" -gU "$readback_out" | awk '{print $2, $3}' | LC_ALL=C sort |
    diff -u "$readback_exports" -
# The interpose table has exactly the listed replacees, and the dylib needs no other SkyLight symbol.
interposed=$(grep -v '^#' "$readback_dir/interposed.txt" | sed 's/:.*//' | LC_ALL=C sort)
"$clt_bin/nm" -u "$readback_out" | awk '$1 ~ /^_(SL|CGS)/ {print substr($1, 2)}' | LC_ALL=C sort |
    diff -u <(printf '%s\n' "$interposed") -
# Each of them is a weak import, so that a process that inherits the insert and never loads SkyLight still launches (the
# non-weak flat-namespace bind of an absent symbol fails the launch). `nm -m` says "weak external" for those, and the
# list has no other kind.
weak_imports=$("$clt_bin/nm" -m -u "$readback_out" | grep -E ' _(SL|CGS)' | grep -c 'weak external' || true)
all_imports=$("$clt_bin/nm" -m -u "$readback_out" | grep -cE ' _(SL|CGS)' || true)
[[ $weak_imports -eq $(printf '%s\n' "$interposed" | wc -l) && $weak_imports -eq $all_imports ]] ||
    { echo "the readback library's SkyLight imports are not all weak imports ($weak_imports weak of $all_imports)" >&2; exit 1; }
tuples=$("$clt_bin/otool" -l "$readback_out" | awk '/sectname __interpose/{f=1} f&&/ size /{print strtonum($2); exit}')
[[ $((tuples / 16)) -eq $(printf '%s\n' "$interposed" | wc -l) ]] || { echo "the interpose table does not have one tuple per listed symbol" >&2; exit 1; }

# The Mach relay. It links libSystem only.
rust_build -p sugarplum-mach-relay --bin sugarplum-mach-relay -- -C link-arg=-Wl,-no_fixup_chains
install -m 0755 "$rust_target/x86_64-apple-darwin/release/sugarplum-mach-relay" "$relay_out"

echo "=== Verification: load commands ==="
for bin in "$readback_out" "$relay_out"; do
    echo "--- $bin ---"
    "$clt_bin/otool" -L "$bin"
    load_commands=$("$clt_bin/otool" -l "$bin")
    if grep -q LC_DYLD_CHAINED_FIXUPS <<< "$load_commands"; then
        echo "ERROR: LC_DYLD_CHAINED_FIXUPS present in $bin" >&2
        exit 1
    fi
    grep -q LC_DYLD_INFO_ONLY <<< "$load_commands" || {
        echo "ERROR: LC_DYLD_INFO_ONLY missing in $bin" >&2
        exit 1
    }
done

# The relay must start in a prefix with no Big Sur framework loaded.
relay_links=$("$clt_bin/otool" -L "$relay_out")
if grep -qE '\.framework/|libobjc' <<< "$relay_links"; then
    echo "ERROR: the relay links a framework: $relay_links" >&2
    exit 1
fi
