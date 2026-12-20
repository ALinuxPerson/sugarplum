#!/usr/bin/env bash
# Mac-side: extracts everything a clean VM setup needs from the user's own Big Sur 11.7.11 (20G1443) installer
# into gitignored media/, from ONE mounted installer. Idempotent: each group is skipped when its files are already
# there (--force redoes them). Run by harness/vm/vm-bootstrap.sh; usable on its own.
#   harness/tools/extract-bootstrap-media.sh [--force | --check] [INSTALLER]
# --check changes nothing: it prints each group as ok or missing and exits 1 if any is missing.
# INSTALLER: see harness/tools/ota-source.sh (default SUGARPLUM_HARNESS_INSTALLER, then InstallAssistant.pkg).
# Groups (all under media/):
#   20G1443/{dyld,root,manifest.txt}   scripts/extract-media.sh: shared cache, Calculator, TextEdit, Finder, Dock,
#                                      SystemUIServer, ControlCenter, launchservicesd, WindowServer
#   20G1443/ui-resources/              AppKit-era resources Calculator needs: SystemAppearance.bundle, framework
#                                      Resources, ColorSync profiles, keyboard layouts, 20 core fonts, ICU 66
#   20G1443/finder-icons/              CoreTypes, IconServices/IconFoundation resources, CoreGlyphs (extract-finder-icons.sh)
#   lsd-probe/out/                     Big Sur lsd and its system job (apple-db)
#   icons/out/                         IconServices jobs and sandbox profiles (apple-icons)
# ipsw lays each extraction out as <dir>/20G1443__MacOS/<path>. Needs ipsw, python3 and (for a pkg or image) hdiutil/xar.
set -Eeuo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
cd "$root"
# shellcheck source=harness/tools/ota-source.sh
source "$here/ota-source.sh"

force=0
check=0
installer=
while (($#)); do
    case $1 in
        --force) force=1 ;;
        --check) check=1 ;;
        -h | --help) echo "Usage: ${0##*/} [--force | --check] [INSTALLER]  (see the header comment)"; exit 0 ;;
        -*) echo "unknown option: $1" >&2; exit 2 ;;
        *) installer=$1 ;;
    esac
    shift
done

build=20G1443
media=$root/media
tmp=
log() { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
die() { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }
cleanup() {
    ota_source_close
    if [[ -n $tmp ]]; then rm -rf "$tmp"; fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# have FILE...: every path exists and is nonempty (or, for a directory, has entries).
have() {
    local f
    for f in "$@"; do
        if [[ -d $f ]]; then [[ -n $(ls -A "$f" 2>/dev/null) ]] || return 1
        else [[ -s $f ]] || return 1; fi
    done
}

# extract OUTDIR PATTERN: one ipsw extraction into OUTDIR/20G1443__MacOS.
extract() {
    local out=$1 pattern=$2
    mkdir -p "$out"
    ipsw ota extract "$OTA_ZIP" --pattern "$pattern" --confirm --output "$out" >"$tmp/ipsw.log" 2>&1 \
        || { tail -n 20 "$tmp/ipsw.log" >&2; die "ipsw extraction into $out failed"; }
}

# Framework Resources directories (and their Versions/Current and Resources links), as "path|version" below
# System/Library. ATS also ships Support.
framework_pattern() {
    local entry path version parts=()
    for entry in \
        'Frameworks/AppKit.framework|C' \
        'PrivateFrameworks/CoreUI.framework|A' \
        'Frameworks/Carbon.framework/Versions/A/Frameworks/HIToolbox.framework|A' \
        'Frameworks/CoreText.framework|A' \
        'Frameworks/CoreGraphics.framework|A' \
        'PrivateFrameworks/UIFoundation.framework|A' \
        'Frameworks/CoreFoundation.framework|A' \
        'Frameworks/Foundation.framework|C' \
        'Frameworks/ApplicationServices.framework/Versions/A/Frameworks/ATS.framework|A'; do
        path=${entry%|*}
        version=${entry#*|}
        path=${path//./\\.}
        parts+=("^System/Library/$path/(Resources|Versions/Current)\$")
        parts+=("^System/Library/$path/Versions/$version/Resources(/|\$)")
        if [[ $entry == *ATS.framework* ]]; then parts+=("^System/Library/$path/Versions/$version/Support(/|\$)"); fi
    done
    local IFS='|'
    printf '%s' "${parts[*]}"
}

ui_pattern() {
    local fonts='SFNS|SFNSItalic|SFNSMono|SFNSMonoItalic|SFNSRounded|SFCompact|SFCompactItalic|SFCompactRounded'
    fonts+='|LucidaGrande|LastResort|Helvetica|HelveticaNeue|Menlo|Monaco|Geneva|Courier|Times|Symbol|ZapfDingbats|Keyboard'
    printf '%s' "^System/Library/CoreServices/SystemAppearance\\.bundle(/|\$)|^System/Library/ColorSync/Profiles(/|\$)"
    printf '%s' "|^System/Library/Keyboard Layouts(/|\$)|^System/Library/Fonts/($fonts)\\.(ttf|ttc|otf|dfont)\$"
    printf '%s' "|^usr/share/icu/icudt66l\\.dat\$|$(framework_pattern)"
}

ui_ready() {
    local r=$media/$build/ui-resources/${build}__MacOS lib=System/Library fw
    have "$r/usr/share/icu/icudt66l.dat" "$r/$lib/Fonts/SFNS.ttf" "$r/$lib/Fonts/LucidaGrande.ttc" "$r/$lib/Fonts/LastResort.otf" \
        "$r/$lib/CoreServices/SystemAppearance.bundle/Contents/Resources/SystemAppearance.car" \
        "$r/$lib/ColorSync/Profiles" "$r/$lib/Keyboard Layouts/AppleKeyboardLayouts.bundle" \
        "$r/$lib/Frameworks/AppKit.framework/Versions/C/Resources/Info.plist" \
        "$r/$lib/PrivateFrameworks/CoreUI.framework/Versions/A/Resources/Info.plist" \
        "$r/$lib/Frameworks/Carbon.framework/Versions/A/Frameworks/HIToolbox.framework/Versions/A/Resources" \
        "$r/$lib/Frameworks/CoreText.framework/Versions/A/Resources" \
        "$r/$lib/Frameworks/CoreGraphics.framework/Versions/A/Resources" \
        "$r/$lib/PrivateFrameworks/UIFoundation.framework/Versions/A/Resources" \
        "$r/$lib/Frameworks/CoreFoundation.framework/Versions/A/Resources" \
        "$r/$lib/Frameworks/Foundation.framework/Versions/C/Resources" \
        "$r/$lib/Frameworks/ApplicationServices.framework/Versions/A/Frameworks/ATS.framework/Versions/A/Support" \
        "$r/$lib/Frameworks/ApplicationServices.framework/Versions/A/Frameworks/ATS.framework/Versions/A/Resources" || return 1
    for fw in "$r/$lib"/Frameworks/{AppKit,CoreText,CoreGraphics,CoreFoundation,Foundation}.framework; do
        [[ -L $fw/Versions/Current && -L $fw/Resources ]] || return 1
    done
}

root_ready() {
    local r=$media/$build
    have "$r/manifest.txt" "$r/dyld/dyld_shared_cache_x86_64" "$r/root/System/Applications/Calculator.app/Contents/MacOS/Calculator" \
        "$r/root/System/Applications/TextEdit.app/Contents/MacOS/TextEdit" \
        "$r/root/System/Library/CoreServices/Finder.app/Contents/MacOS/Finder" \
        "$r/root/System/Library/CoreServices/Dock.app/Contents/MacOS/Dock" \
        "$r/root/System/Library/CoreServices/launchservicesd"
}

fi_default_ready() {
    local l=$media/$build/finder-icons/${build}__MacOS/System/Library
    have "$l/CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns" \
        "$l/CoreServices/CoreTypes.bundle/Contents/Info.plist" \
        "$l/PrivateFrameworks/IconServices.framework/Versions/A/Resources/Info.plist" \
        "$l/PrivateFrameworks/IconFoundation.framework/Versions/A/Resources/Info.plist"
}
fi_glyphs_ready() {
    local l=$media/$build/finder-icons/${build}__MacOS/System/Library/CoreServices b
    for b in CoreGlyphs CoreGlyphsPrivate; do
        [[ -n $(find "$l/$b.bundle" -type f -name Assets.car -size +0c -print 2>/dev/null) ]] || return 1
    done
}
lsd_ready() {
    local r=$media/lsd-probe/out/${build}__MacOS
    have "$r/usr/libexec/lsd" "$r/System/Library/LaunchDaemons/com.apple.lsd.plist"
}
icons_ready() {
    local r=$media/icons/out/${build}__MacOS/System/Library
    have "$r/CoreServices/iconservicesd" "$r/CoreServices/iconservicesagent" \
        "$r/LaunchDaemons/com.apple.iconservices.iconservicesd.plist" \
        "$r/LaunchAgents/com.apple.iconservices.iconservicesagent.plist" \
        "$r/Sandbox/Profiles/system.sb" "$r/Sandbox/Profiles/com.apple.iconservicesd.sb" \
        "$r/Sandbox/Profiles/com.apple.iconservicesagent.sb"
}

pending=()
if ((force)); then
    pending=(root ui fi_default fi_glyphs lsd icons)
else
    root_ready || pending+=(root)
    ui_ready || pending+=(ui)
    fi_default_ready || pending+=(fi_default)
    fi_glyphs_ready || pending+=(fi_glyphs)
    lsd_ready || pending+=(lsd)
    icons_ready || pending+=(icons)
fi

if ((check)); then
    for group in root ui fi_default fi_glyphs lsd icons; do
        if [[ " ${pending[*]} " == *" $group "* ]]; then echo "media $group: missing"; else echo "media $group: ok"; fi
    done
    ((${#pending[@]} == 0)) || exit 1
    exit 0
fi

mkdir -p "$media"
tmp=$(mktemp -d "$media/.bootstrap-media.XXXXXX")
# ipsw renames extracted files, so its temporary data must be on the output volume.
export TMPDIR=$tmp

if ((${#pending[@]})); then
    log "pending media groups: ${pending[*]}"
    ota_source_open ${installer:+"$installer"}
    export SUGARPLUM_HARNESS_OTA_ZIP=$OTA_ZIP
    for group in "${pending[@]}"; do
        log "extracting group: $group"
        case $group in
            root)
                args=(--ota-zip "$OTA_ZIP" --extra-pattern '^System/Applications/TextEdit\.app/')
                # An earlier partial extraction (for example without TextEdit) must be replaced.
                if [[ -e $media/$build ]]; then args+=(--force); fi
                bash scripts/extract-media.sh "${args[@]}" ;;
            ui) extract "$media/$build/ui-resources" "$(ui_pattern)" ;;
            fi_default) "$here/extract-finder-icons.sh" ;;
            fi_glyphs) "$here/extract-finder-icons.sh" --glyphs ;;
            lsd) extract "$media/lsd-probe/out" '^usr/libexec/lsd$|^System/Library/LaunchDaemons/com\.apple\.lsd\.plist$' ;;
            icons)
                extract "$media/icons/out" '/(com[.]apple[.]iconservices[.])?iconservices[a-z]+([.]plist)?$'
                extract "$media/icons/out" '/Sandbox/Profiles/(com[.]apple[.]iconservices[a-z]+|system)[.]sb$' ;;
        esac
    done
else
    log 'all media groups already present'
fi

# ipsw writes every file 0644; the runners need the executable bit on Mach-O binaries.
for dir in "$media/$build/root" "$media/$build/ui-resources" "$media/$build/finder-icons" "$media/lsd-probe/out" "$media/icons/out"; do
    if [[ -d $dir ]]; then python3 -I "$here/normalize-media-modes.py" "$dir" >/dev/null; fi
done

root_ready || die "media/$build is incomplete (dyld, Calculator, TextEdit, Finder, Dock, launchservicesd)"
ui_ready || die "media/$build/ui-resources is incomplete"
fi_default_ready || die "media/$build/finder-icons is missing CoreTypes or the icon frameworks"
fi_glyphs_ready || die "media/$build/finder-icons is missing CoreGlyphs"
lsd_ready || die 'media/lsd-probe/out is missing lsd or its job'
icons_ready || die 'media/icons/out is missing the IconServices jobs or sandbox profiles'
log "media ready under $media"
du -sh "$media/$build"/{dyld,root,ui-resources,finder-icons} "$media/lsd-probe" "$media/icons" 2>/dev/null || true
