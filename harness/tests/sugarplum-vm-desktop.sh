#!/usr/bin/env bash
# SDDM desktop clients. The parent stops this supervisor before shutting down Darling.
# shellcheck disable=SC2154 # selection comes from sugarplum-vm-apps.sh
set -Eeuo pipefail
work=$HOME/sugarplum-work
stage=$work/stage
logs=$1 sock=$2 ws=$3
probe=$stage/dist/experiments/big-sur-cache
[[ $DPREFIX == "$work/prefix-apple-desktop" && ! -L $DPREFIX ]]
trap 'kill -TERM "$ws" 2>/dev/null || true' ERR
trap 'exit 0' TERM HUP INT
for ((i=0; i<150; i++)); do
    [[ -S $sock ]] && break
    sleep .2
done
test -S "$sock"
test -s "$DPREFIX/usr/local/libexec/sugarplum-runningboardd"
dsmos_key=$(< "$work/secrets/dsmos-key")
test "${#dsmos_key}" = 64
source "$stage/sugarplum-vm-apps.sh"
source "$stage/sugarplum-vm-dock-setup.sh"
timeout -k 3 25 darling shell uname -a </dev/null
version=/System/Library/CoreServices/SystemVersion.plist
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null
timeout -k 2 10 darling shell sw_vers </dev/null | tee "$logs/version.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/version.log"

finder_images="$selection:$(paste -sd: "$stage/finder-images.txt")"
start_desktop_client Dock "$finder_images:$(paste -sd: "$stage/dock-images.txt")" \
    :/usr/local/libexec/libapple-db-shim.dylib:/usr/local/libexec/libapple-icons-cache.dylib:/usr/local/libexec/libapple-dock-prefs-shim.dylib
start_desktop_client Finder "$finder_images" '' -QuitMenuItem YES
wait
