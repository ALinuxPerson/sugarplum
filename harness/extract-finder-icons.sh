#!/usr/bin/env bash
# Extract only Big Sur icon resources for the isolated Finder experiment on macOS.
set -euo pipefail
cd "$(dirname "$0")/.."
out=$PWD/media/20G1443/finder-icons
work=$(mktemp -d "$PWD/media/finder-icons.XXXXXX")
mount=$(mktemp -d /private/tmp/a4d-icons.XXXXXX)
mounted=0
cleanup() {
    if ((mounted)); then hdiutil detach "$mount" || return; fi
    rmdir "$mount"
    rm -f "$work/SharedSupport.dmg"
    rmdir "$work"
}
trap cleanup EXIT
xar -xf InstallAssistant.pkg -C "$work" SharedSupport.dmg
hdiutil attach -readonly -nobrowse -noverify -mountpoint "$mount" "$work/SharedSupport.dmg"
mounted=1
# ipsw renames extracted files, so temporary data must be on the output volume.
export TMPDIR="$work"
archives=("$mount"/com_apple_MobileAsset_MacSoftwareUpdate/*.zip)
info=$(ipsw ota info "${archives[0]}" 2>&1)
[[ $info == *20G1443* ]] || { echo 'Expected Big Sur 20G1443' >&2; exit 1; }
pattern='System/Library/(CoreServices/CoreTypes\.bundle/Contents/(Resources/|Info\.plist$)|PrivateFrameworks/(IconServices|IconFoundation)\.framework/Versions/A/Resources/)'
ipsw ota extract "${archives[0]}" --pattern "$pattern" --confirm --output "$out"
library=$out/20G1443__MacOS/System/Library
test -s "$library/CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns"
test -s "$library/CoreServices/CoreTypes.bundle/Contents/Info.plist"
test -s "$library/PrivateFrameworks/IconServices.framework/Versions/A/Resources/Info.plist"
