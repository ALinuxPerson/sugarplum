#!/usr/bin/env bash
# Writes a decrypted thin x86_64 copy of a DSMOS-protected Mach-O for static analysis (otool, objdump).
# Usage: harness/dsmos-decrypt.sh <universal-or-thin Mach-O> <output under media/>
#        harness/dsmos-decrypt.sh --self-test
# Builds harness/dsmos-decrypt.c with the dsmos/blowfish sources extracted from patch 0002, as test-dsmos.sh does.
# The key comes from DARLING_DSMOS_KEY, else .env, and is never printed. Output must be inside the gitignored
# media/ directory because it is Apple code. --self-test decrypts the Finder and checks its entry prologue.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
patch=$root/patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch
finder=$root/media/20G1443/root/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
finder_sha=5d7d0db44dbe733892220377c67e7417ba4b918abde4d347433a0f24badd1e82
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [[ -z ${DARLING_DSMOS_KEY:-} && -f $root/.env ]]; then
    key=$(sed -nE 's/^(export[[:space:]]+)?DARLING_DSMOS_KEY=(.*)$/\2/p' "$root/.env" | tail -n 1)
    key=${key#[\"\']}
    key=${key%[\"\']}
    export DARLING_DSMOS_KEY=$key
fi
if [[ -z ${DARLING_DSMOS_KEY:-} ]]; then
    echo 'DARLING_DSMOS_KEY is not set and .env has none' >&2
    exit 1
fi
mkdir "$tmp/src"
(cd "$tmp/src" && git apply --whitespace=nowarn --include='*/dsmos.*' --include='*/mldr_blowfish.*' "$patch")
src=$tmp/src/src/startup/mldr
clang -Wall -Wextra -I"$src" "$root/harness/tools/dsmos-decrypt.c" "$src/dsmos.c" "$src/mldr_blowfish.c" -o "$tmp/dsmos-decrypt"

if [[ ${1:-} == --self-test ]]; then
    [[ -f $finder ]] || { echo 'media/ lacks the Finder' >&2; exit 1; }
    [[ $(shasum -a 256 "$finder" | cut -d' ' -f1) == "$finder_sha" ]] || { echo 'Finder SHA-256 mismatch' >&2; exit 1; }
    mkdir -p "$root/media"
    out=$(mktemp "$root/media/dsmos-selftest.XXXXXX")
    trap 'rm -rf "$tmp" "$out"' EXIT
    "$tmp/dsmos-decrypt" "$finder" "$out"
    got=$(xxd -s 0x16e135 -l 8 -p "$out")
    if [[ $got == 554889e5415653e8 ]]; then echo 'PASS Finder prologue 55 48 89 e5 41 56 53 e8 at slice offset 0x16e135'; exit 0; fi
    echo "FAIL Finder prologue (got $got)" >&2
    exit 1
fi

if [[ $# -ne 2 ]]; then
    echo "Usage: $0 <Mach-O> <output under media/> | --self-test" >&2
    exit 2
fi
mkdir -p "$root/media"
mkdir -p "$(dirname "$2")"
outdir=$(cd "$(dirname "$2")" && pwd -P)
case $outdir/ in
    "$(cd "$root/media" && pwd -P)"/*) ;;
    *) echo "Refusing to write outside $root/media/" >&2; exit 2 ;;
esac
"$tmp/dsmos-decrypt" "$1" "$outdir/$(basename "$2")"
echo "Wrote $outdir/$(basename "$2")"
