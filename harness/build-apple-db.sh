#!/bin/bash
# Stage the Intel Big Sur database daemon and system launchd job.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=${1:?Supply the extracted Big Sur root containing usr and System}
out=$(mktemp -d)
trap 'rm -f "$out/lsd"; rmdir "$out"' EXIT
lipo "$root/usr/libexec/lsd" -thin x86_64 -output "$out/lsd"
"$here/vm-scp.sh" "$out/lsd" \
    "$root/System/Library/LaunchDaemons/com.apple.lsd.plist" vm:aqua4darling-work/stage/apple-lsd/
