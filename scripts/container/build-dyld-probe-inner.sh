#!/usr/bin/env bash
# build-dyld-probe-inner.sh SRC BUILD OUT DARLING PROBE URL - runs inside the cross-build container for
# scripts/build-dyld-probe.sh. Builds the dyld of the commit PROBE (from the repository URL) with the sources and the build
# directory of Darling at the commit DARLING, and writes OUT/dyld-cache-probe. The files that PROBE changes are put in place
# for the build only: the stock ones come back however it ends, with a fresh mtime so that the next stock build relinks dyld.
set -Eeuo pipefail
[[ $# -eq 6 ]] || { sed -n '2p' "$0" >&2; exit 2; }
src=$1 build=$2 out=$3 darling=$4 probe=$5 url=$6
dyld=$src/src/external/dyld
die() { echo "ERROR: $*" >&2; exit 1; }

[[ $(git -C "$src" rev-parse HEAD) == "$darling" ]] ||
    die "the Darling sources are not at the pinned commit $darling; run just build-darling first"
stock=$(git -C "$src" rev-parse "$darling:src/external/dyld")
[[ $(git -C "$dyld" rev-parse HEAD) == "$stock" && -z $(git -C "$dyld" status --porcelain) ]] ||
    die "src/external/dyld is not the clean commit $stock; run scripts/cross-build-darling.sh --sync-only"
git -C "$dyld" cat-file -e "$probe^{commit}" 2>/dev/null || git -C "$dyld" fetch --quiet --no-tags "$url" "$probe" ||
    die "$url does not have the commit $probe (is it pushed?)"
[[ $(git -C "$dyld" rev-parse "$probe^@") == "$stock" ]] ||
    die "the probe commit $probe is not one commit on top of $stock, the dyld that Darling pins: rebase the branch cache-probe of darling-dyld and pin it"

files=()
while IFS=$'\t' read -r status file; do
    [[ $status == M ]] || die "the probe commit may only change files that exist, but it has $status $file"
    files+=("$file")
done < <(git -C "$dyld" diff --no-renames --name-status "$stock" "$probe")
[[ ${#files[@]} -gt 0 ]] || die "the probe commit $probe changes nothing"

backup=$(mktemp -d)
restore() {
    local file rc=$?
    for file in "${files[@]}"; do cat "$backup/$file" > "$dyld/$file" || { rc=1; echo "ERROR: could not restore $dyld/$file" >&2; }; done
    rm -rf "$backup"
    exit "$rc"
}
for file in "${files[@]}"; do
    mkdir -p "$backup/$(dirname "$file")"
    cp "$dyld/$file" "$backup/$file"
done
trap restore EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
for file in "${files[@]}"; do git -C "$dyld" show "$probe:$file" > "$dyld/$file"; done

cmake --build "$build" -j 8 --target system_loader
output=$(find "$build/src/external/dyld" -type f -name dyld -print -quit)
[[ -n $output ]] || die "the build left no dyld in $build/src/external/dyld"
cp "$output" "$out/dyld-cache-probe"
file "$out/dyld-cache-probe"
grep -aqF 'DARLING_DYLD_CACHE_PROBE_IMAGE' "$out/dyld-cache-probe" || die 'the built dyld lacks the cache probe'
