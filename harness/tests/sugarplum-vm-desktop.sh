#!/usr/bin/env bash
# SDDM desktop clients: sugarplum-vm-desktop.sh LOGDIR SOCKET COMPOSITOR_PID KEYBOARD_LAYOUT. The parent stops this supervisor
# before shutting down Darling, and then removes the Mach relay that is installed here. Finder, and Calculator, which RunningBoard
# starts, are on Apple's own SkyLight, and Dock is on our pinned one.
# shellcheck disable=SC2154 # selection comes from sugarplum-vm-apps.sh
set -Eeuo pipefail
work=$HOME/sugarplum-work
stage=$work/stage
logs=$1 sock=$2 ws=$3 keyboard_layout=$4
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
# shellcheck source=harness/tests/sugarplum-vm-relay.sh
source "$stage/sugarplum-vm-relay.sh"
# shellcheck source=harness/tests/sugarplum-vm-apple-skylight.sh
source "$stage/sugarplum-vm-apple-skylight.sh"
source "$stage/sugarplum-vm-dock-setup.sh"
# The apps' layout, and the relay with launchservicesd's images, as in sugarplum-vm-dock.sh. launchd loads the relay's job as
# Darling boots, and it connects to the compositor then.
apple_skylight_keyboard_layout "$keyboard_layout"
relay_install "$DPREFIX" "$sock" "$logs/mach-relay.log" "$(paste -sd: "$probe/calculator-boundary-selection.txt")"
timeout -k 3 25 darling shell uname -a </dev/null
version=/System/Library/CoreServices/SystemVersion.plist
timeout -k 2 10 darling shell /bin/cp -f "/Volumes/SystemRoot$probe/overlays$version" "$version" </dev/null
timeout -k 2 10 darling shell sw_vers </dev/null | tee "$logs/version.log"
grep -Eq '^BuildVersion:[[:space:]]+20G1443$' "$logs/version.log"
# `false` and not `exit`, for the ERR trap to end the session.
relay_wait "$logs/mach-relay.log" || { echo 'the Mach relay did not start (see relay-launchd.log): ending the session' >&2; false; }

finder_images="$selection:$(paste -sd: "$stage/finder-images.txt")"
start_desktop_client Dock "$finder_images:$(paste -sd: "$stage/dock-images.txt")" \
    :/usr/local/libexec/libapple-db-shim.dylib:/usr/local/libexec/libapple-icons-cache.dylib:/usr/local/libexec/libapple-dock-prefs-shim.dylib
# shellcheck disable=SC2034 # read by start_desktop_client
launch_readback=1
start_desktop_client Finder "$finder_images:$apple_skylight" '' -QuitMenuItem YES
wait
