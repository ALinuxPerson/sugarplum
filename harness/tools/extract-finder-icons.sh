#!/usr/bin/env bash
# Extract additional Big Sur resources or the process manager for older media trees on macOS.
# The installer comes from harness/tools/ota-source.sh (SUGARPLUM_HARNESS_INSTALLER, default InstallAssistant.pkg).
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
# shellcheck source=harness/tools/ota-source.sh
source harness/tools/ota-source.sh
out=$PWD/media/20G1443/finder-icons
mkdir -p media
work=$(mktemp -d "$PWD/media/finder-icons.XXXXXX")
cleanup() {
    ota_source_close
    rmdir "$work"
}
trap cleanup EXIT
# The installer is SUGARPLUM_HARNESS_INSTALLER (default InstallAssistant.pkg), or an open zip in SUGARPLUM_HARNESS_OTA_ZIP.
ota_source_open
# ipsw renames extracted files, so temporary data must be on the output volume.
export TMPDIR="$work"
archives=("$OTA_ZIP")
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
