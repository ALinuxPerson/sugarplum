#!/usr/bin/env bash
# Offline checks (Mac) for the mldr DSMOS decryption in patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch.
# Extracts the new dsmos/blowfish sources from the patch, builds them with harness/test-dsmos.c and checks key
# rejection (missing, 63 bytes, case-flipped) and acceptance of DARLING_DSMOS_KEY from .env, then decrypts two Finder
# pages from media/. The key is read from .env, passed through the environment and never printed.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
patch=$root/patches/darling/0002-mldr-decrypt-dsmos-protected-segments.patch
finder=$root/media/20G1443/root/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
finder_sha=5d7d0db44dbe733892220377c67e7417ba4b918abde4d347433a0f24badd1e82
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail=0
check() { # check NAME EXPECTED ACTUAL
    if [[ $2 == "$3" ]]; then echo "PASS $1"; else echo "FAIL $1 (expected $2, got $3)"; fail=1; fi
}

mkdir "$tmp/src"
(cd "$tmp/src" && git apply --whitespace=nowarn --include='*/dsmos.*' --include='*/mldr_blowfish.*' "$patch")
src=$tmp/src/src/startup/mldr
clang -Wall -Wextra -I"$src" "$root/harness/tests/test-dsmos.c" "$src/dsmos.c" "$src/mldr_blowfish.c" -o "$tmp/test-dsmos"

key=
if [[ -f $root/.env ]]; then
    key=$(sed -nE 's/^(export[[:space:]]+)?DARLING_DSMOS_KEY=(.*)$/\2/p' "$root/.env" | tail -n 1)
    key=${key#[\"\']}
    key=${key%[\"\']}
fi

out=$(env -u DARLING_DSMOS_KEY "$tmp/test-dsmos" init || true)
check "missing key rejected" ENOKEY "$out"
if [[ -z $key ]]; then
    echo "SKIP key tests: DARLING_DSMOS_KEY not found in .env"; exit 1
fi
out=$(DARLING_DSMOS_KEY=${key%?} "$tmp/test-dsmos" init || true)
check "63-byte key rejected" EINVAL "$out"
flipped=$(printf %s "$key" | tr 'A-Za-z' 'a-zA-Z')
out=$(DARLING_DSMOS_KEY=$flipped "$tmp/test-dsmos" init || true)
check "case-flipped key rejected" EKEYREJECTED "$out"
out=$(DARLING_DSMOS_KEY=$key "$tmp/test-dsmos" init || true)
check ".env key accepted (key check)" ok "$out"
if [[ $out != ok ]]; then
    echo "The .env key fails the key check; skipping the Finder page checks."
    exit 1
fi

if [[ ! -f $finder ]]; then
    echo "SKIP Finder page checks: media/ is absent"; exit "$fail"
fi
check "Finder SHA-256" "$finder_sha" "$(shasum -a 256 "$finder" | cut -d' ' -f1)"
if DARLING_DSMOS_KEY=$key "$tmp/test-dsmos" finder "$finder"; then echo "PASS Finder pages"; else echo "FAIL Finder pages"; fail=1; fi
exit "$fail"
