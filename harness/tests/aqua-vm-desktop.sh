#!/usr/bin/env bash
# SDDM desktop clients. The parent stops this supervisor before shutting down Darling.
# shellcheck disable=SC2154 # selection comes from aqua-vm-apps.sh
set -Eeuo pipefail
work=$HOME/aqua4darling-work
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
test -s "$DPREFIX/usr/local/libexec/aqua-runningboardd"
dsmos_key=$(< "$work/secrets/dsmos-key")
test "${#dsmos_key}" = 64
source "$stage/aqua-vm-apps.sh"
source "$stage/aqua-vm-dock-setup.sh"
timeout -k 3 25 darling shell uname -a </dev/null
version=/System/Library/CoreServices/SystemVersion.plist
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null
timeout -k 2 10 darling shell sw_vers </dev/null | tee "$logs/version.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/version.log"

start_client() {
    local name=$1 images=$2 extra=$3
    shift 3
    mkdir "$logs/$name"
    darling shell /usr/bin/env A4D_SKYLIGHT_SEND_OPEN_APPLICATION=1 A4D_SKYLIGHT_EVENT_PATH=native \
        "A4D_SKYLIGHT_WINDOWSERVER_SOCK=/Volumes/SystemRoot$sock" \
        "A4D_SKYLIGHT_LOG_FILE=/Volumes/SystemRoot$logs/$name/skylight.log" \
        DYLD_SHARED_REGION=private "DYLD_SHARED_CACHE_DIR=/Volumes/SystemRoot$work/media/dyld" \
        "DARLING_DYLD_CACHE_PROBE_IMAGE=$images" OBJC_DISABLE_PREOPTIMIZATION=YES \
        "DYLD_INSERT_LIBRARIES=/usr/lib/libdarling_crash_trace.dylib:/usr/lib/libaqua-app-metadata-test.dylib$extra" \
        "DARLING_DSMOS_KEY=$dsmos_key" "/System/Library/CoreServices/$name.app/Contents/MacOS/$name" \
        -NSWindowHostsLayersInWindowServer NO -ApplePersistenceIgnoreState YES "$@" \
        </dev/null > "$logs/$name/app.log" 2>&1 &
    echo "$!" > "$logs/$name/host.pid"
}
finder_images="$selection:$(paste -sd: "$stage/finder-images.txt")"
start_client Dock "$finder_images:$(paste -sd: "$stage/dock-images.txt")" \
    :/usr/local/libexec/libapple-db-shim.dylib:/usr/local/libexec/libapple-icons-cache.dylib:/usr/local/libexec/libapple-dock-prefs-shim.dylib
start_client Finder "$finder_images" '' -QuitMenuItem YES
wait
