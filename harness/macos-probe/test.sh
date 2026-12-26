#!/bin/bash
# Offline test of the generic tracer on this Mac (x86_64 binaries run under Rosetta). It builds, in a
# scratch directory under dist/ that it removes:
#   - a fake library (trace/test/fake_lib.c) with functions of known signatures: six ints, ten
#     integer arguments, mixed int/float/double, a 16-word struct by value, CGPoint + CGRect by value,
#     a CGRect result, out pointers, a variadic function, CoreFoundation arguments and results, a
#     callback that nests traced calls, and a function the library lacks,
#   - the tracer (the shipped trace.c, trace_json.c, trace_generic.c and trace_generic.S) compiled
#     against trace/test/test-table.def instead of the SkyLight table,
#   - an executable (trace/test/test_main.c) that calls everything and checks every result.
# The executable runs plain and with the tracer inserted (both must pass), then trace/test/check_trace.py
# checks the JSONL of five tracer configurations (one ends with `_exit`). Also runs gen-trace-table.py on the real inputs and
# `trace-diff.py --self-test`. Exits non-zero on any failure.
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
project_root=$(cd "$here/../.." && pwd)
clang_bin=/Library/Developer/CommandLineTools/usr/bin/clang
sdk_dir=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk
export TMPDIR=/tmp

mkdir -p "$project_root/dist"
scratch=$(mktemp -d "$project_root/dist/macos-probe-test.XXXXXX")
trap 'rm -rf "$scratch"' EXIT

common=(-arch x86_64 -mmacosx-version-min=11.0 -isysroot "$sdk_dir" -O2 -g -Wall -Wextra
    -Wno-unused-parameter "-Wl,-no_fixup_chains")
trace="$here/trace"

echo "=== build ==="
"$clang_bin" "${common[@]}" -dynamiclib -install_name @rpath/libspfake.dylib \
    -framework CoreFoundation -framework CoreGraphics \
    -o "$scratch/libspfake.dylib" "$trace/test/fake_lib.c"
"$clang_bin" "${common[@]}" -dynamiclib -install_name @rpath/libsugarplum-trace.dylib \
    -framework CoreFoundation -framework CoreGraphics -L"$scratch" -lspfake "-Wl,-rpath,$scratch" \
    -Wl,-undefined,dynamic_lookup -I"$trace" "-DSP_TRACE_TABLE=\"$trace/test/test-table.def\"" \
    -o "$scratch/libsugarplum-trace.dylib" "$trace/trace.c" "$trace/trace_json.c" \
    "$trace/trace_generic.c" "$trace/trace_generic.S"
"$clang_bin" "${common[@]}" -framework CoreFoundation -framework CoreGraphics -L"$scratch" -lspfake \
    "-Wl,-rpath,$scratch" -Wl,-undefined,dynamic_lookup \
    -o "$scratch/test_main" "$trace/test/test_main.c"
for f in libspfake.dylib libsugarplum-trace.dylib test_main; do
    codesign -f -s - "$scratch/$f" 2>/dev/null
done
tuples=$(/Library/Developer/CommandLineTools/usr/bin/otool -l "$scratch/libsugarplum-trace.dylib" |
    awk '/sectname __interpose/{f=1} f&&/ size /{print $2; exit}')
echo "interpose tuples: $((tuples / 16)) (table lines: $(grep -c '^SP_FN(' "$trace/test/test-table.def"))"
[[ $((tuples / 16)) -eq $(grep -c '^SP_FN(' "$trace/test/test-table.def") ]]

echo "=== plain run ==="
"$scratch/test_main"

run_traced() { # DIR [ENV=VALUE...]
    local dir=$1
    shift
    mkdir -p "$dir"
    env DYLD_INSERT_LIBRARIES="$scratch/libsugarplum-trace.dylib" SUGARPLUM_HARNESS_TRACE_DIR="$dir" "$@" \
        "$scratch/test_main"
}

echo "=== traced runs ==="
run_traced "$scratch/full" SUGARPLUM_HARNESS_TRACE_BACKTRACE=3
run_traced "$scratch/cap" SUGARPLUM_HARNESS_TRACE_MAX_CALLS=5
run_traced "$scratch/filter" SUGARPLUM_HARNESS_TRACE_FILTER=fk_six,fk_ten,fk_count \
    SUGARPLUM_HARNESS_TRACE_SKIP=fk_six
run_traced "$scratch/unlimited" SUGARPLUM_HARNESS_TRACE_MAX_CALLS=0
# Sudden termination: _exit after the periodic _trace_counts interval, no atexit handlers.
mkdir -p "$scratch/sudden"
env DYLD_INSERT_LIBRARIES="$scratch/libsugarplum-trace.dylib" SUGARPLUM_HARNESS_TRACE_DIR="$scratch/sudden" \
    "$scratch/test_main" sudden
ls "$scratch/full"

echo "=== JSONL checks ==="
python3 "$trace/test/check_trace.py" --full "$scratch/full" --cap "$scratch/cap" \
    --filter "$scratch/filter" --unlimited "$scratch/unlimited" --sudden "$scratch/sudden"

echo "=== gen-trace-table.py on the real inputs ==="
summary=$(python3 "$here/gen-trace-table.py" --out "$scratch/real-table.def")
echo "$summary"
lines=$(grep -c '^SP_FN(' "$scratch/real-table.def")
names=$(grep -vc '^#' "$trace/skylight-functions-20G1443.txt")
wrapped=$(grep -c '^SP_INTERPOSE(' "$trace/trace_skylight.c")
[[ $lines -eq $((names - wrapped)) ]]
# Every signature line has its typed entry.
[[ $(grep -c '^SP_FN(.*, ".\+")' "$scratch/real-table.def") -eq $(grep -c '^[^#]' "$trace/signatures.txt") ]]

echo "=== trace-diff.py --self-test ==="
python3 "$here/trace-diff.py" --self-test

echo "test.sh: all passed"
