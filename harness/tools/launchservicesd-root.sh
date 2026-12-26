#!/usr/bin/env bash
# Print the directory of extracted Big Sur files that has launchservicesd, for compat/shims/build-apple-lsd.sh. Extracts the
# daemon from the installer first (extract-finder-icons.sh) if no media tree has it. Only the path goes to stdout.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
daemon=System/Library/CoreServices/launchservicesd
# Earlier media extractions kept the daemon in the checkpoint 73 probe tree.
for root in media/20G1443/root media/lsd-probe/out/20G1443__MacOS media/20G1443/launchservices/20G1443__MacOS; do
    if [[ -f $repo/$root/$daemon ]]; then echo "$repo/$root"; exit 0; fi
done
"$repo/harness/tools/extract-finder-icons.sh" --launchservicesd >&2
[[ -f $repo/$root/$daemon ]] || { echo "ERROR: the extraction wrote no $root/$daemon" >&2; exit 1; }
echo "$repo/$root"
