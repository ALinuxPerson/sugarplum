#!/usr/bin/env bash
# Extract additional Big Sur resources or the process manager for older media trees on macOS.
set -euo pipefail
glyphs=0
menu_extra=
case $#:${1:-} in
    0:) ;;
    1:--glyphs) glyphs=1 ;;
    1:--launchservicesd) ;;
    1:--eject) menu_extra=Eject ;;
    2:--menu-extra)
        case ${2:-} in
            Eject|TimeMachine|VPN) menu_extra=$2 ;;
            *) echo "Unsupported menu extra: ${2:-} (expected Eject, TimeMachine, or VPN)" >&2; exit 2 ;;
        esac ;;
    *) echo "Usage: $0 [--glyphs|--launchservicesd|--eject|--menu-extra Eject|TimeMachine|VPN]" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/../.."
out=$PWD/media/20G1443/finder-icons
work=$(mktemp -d "$PWD/media/finder-icons.XXXXXX")
mount=$(mktemp -d /private/tmp/sugarplum-icons.XXXXXX)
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
if [[ -n $menu_extra ]]; then
    out=$PWD/media/20G1443/menu-extras
    pattern="^System/Library/CoreServices/Menu Extras/${menu_extra}\.menu/"
elif [[ ${1:-} == --launchservicesd ]]; then
    out=$PWD/media/20G1443/launchservices
    pattern='^System/Library/CoreServices/launchservicesd$'
elif ((glyphs)); then
    pattern='System/Library/CoreServices/CoreGlyphs(Private)?\.bundle/'
else
    pattern='System/Library/(CoreServices/CoreTypes\.bundle/Contents/(Resources/|Info\.plist$)|PrivateFrameworks/(IconServices|IconFoundation)\.framework/Versions/A/Resources/)'
fi
ipsw ota extract "${archives[0]}" --pattern "$pattern" --confirm --output "$out"
library=$out/20G1443__MacOS/System/Library
if [[ -n $menu_extra ]]; then
    test -s "$library/CoreServices/Menu Extras/$menu_extra.menu/Contents/MacOS/$menu_extra"
elif [[ ${1:-} == --launchservicesd ]]; then
    test -s "$library/CoreServices/launchservicesd"
elif ((glyphs)); then
    for bundle in "$library"/CoreServices/CoreGlyphs{,Private}.bundle; do
        if [[ ! -d $bundle || -z $(find "$bundle" -type f -name Assets.car -size +0c -print) ]]; then
            echo "Missing nonempty Assets.car in $bundle" >&2
            exit 1
        fi
    done
else
    test -s "$library/CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns"
    test -s "$library/CoreServices/CoreTypes.bundle/Contents/Info.plist"
    test -s "$library/PrivateFrameworks/IconServices.framework/Versions/A/Resources/Info.plist"
fi
