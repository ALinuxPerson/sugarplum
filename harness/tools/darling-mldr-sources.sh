#!/usr/bin/env bash
# darling-mldr-sources.sh DIR: write the DSMOS decryption that our Darling fork adds to its loader (dsmos.{c,h} and
# mldr_blowfish.{c,h} of src/startup/mldr) to DIR, at the commit that the submodule `darling` pins. test-dsmos.sh and
# dsmos-decrypt.sh build with them. They come from the checkout in darling/ if there is one with that commit, else from GitHub:
# a Git fetch of only the commit, the folders and the files that are needed. Git checks everything it receives against the
# hash of the pinned commit, so the network is not trusted. target/darling-files.git keeps what was fetched.
set -euo pipefail
[[ $# -eq 1 && -d $1 ]] || { echo "Usage: $0 DIR" >&2; exit 2; }
root=$(cd "$(dirname "$0")/../.." && pwd)
pin=$("$root/scripts/submodule-pin.sh" darling)
has() { GIT_NO_LAZY_FETCH=1 git -C "$1" cat-file -e "$pin^{commit}" 2>/dev/null; }

repo=$root/darling
# Without its files, Git would take the repository around it.
if [[ ! -e $repo/.git ]] || ! has "$repo"; then
    repo=$root/target/darling-files.git
    if [[ ! -d $repo ]]; then git init -q --bare "$repo"; fi
    if ! has "$repo"; then
        url=$("$root/scripts/submodule-pin.sh" darling url)
        git -C "$repo" config remote.origin.url "$url"
        git -C "$repo" fetch --quiet --no-tags --depth 1 --filter=tree:0 origin "$pin" ||
            { echo "darling-mldr-sources: $url does not have the commit $pin (is it pushed?)" >&2; exit 1; }
    fi
fi
for f in dsmos.c dsmos.h mldr_blowfish.c mldr_blowfish.h; do
    git -C "$repo" show "$pin:src/startup/mldr/$f" > "$1/$f"
done
