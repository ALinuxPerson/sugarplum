#!/usr/bin/env bash
# Sourced by the VM runners: assembles a Darling prefix from scratch, so no runner depends on another runner's prefix.
#   aqua_prefix_ensure LAYER PREFIX   create PREFIX with LAYER if it is missing; reuse it when its stamp matches;
#                                     rebuild it when the stamp is stale; refuse a prefix that has no stamp
#                                     (a hand-built one) rather than touch it
# Layers, declared in aqua_prefix_layer_* below (finder includes base; apple-skylight is base without the SkyLight
# overlay, so SkyLight resolves to Apple's own image when a runner lists it in the cache selection):
#   base    Big Sur resources (fonts, ColorSync, keyboard layouts, SystemAppearance, ICU 66, framework Resources with
#           their Versions/Current and Resources links), the overlays (SkyLight over SkyLightStock, crash trace,
#           eligibility, metadata probe, SystemVersion.plist), dyld-cache-probe as usr/lib/dyld and the patched iokitd
#   apple-skylight  base, but no SkyLight and SkyLightStock overlay files (Darling's stock SkyLight stays where the
#           image does not come from the Big Sur cache), for the Mach relay runner
#   finder  base + Finder.app and Dock.app (hash-checked), the Finder eligibility variant, CoreTypes, IconServices,
#           IconFoundation and CoreGlyphs, the System/Volumes/Data forwarders, the stripped FileCoordination plist,
#           /Users/<user>/FinderTest and the readback library. Our SkyLight overlay is at SkyLight's path, for Dock and
#           the others on it; sugarplum-vm-finder.sh lists Apple's SkyLight in the cache selection, which wins over the file
# Inputs come from ~/sugarplum-work/stage/bootstrap/, staged by harness/vm/vm-bootstrap.sh and, for the overlay trees, `just vm-stage` (each tree has a .sig file).
# Two kinds of content:
#  - Immutable inputs, in the stamp (<prefix>/.sugarplum-prefix): layer, AQUA_PREFIX_VERSION, the hash of this script,
#    the Darling archive hash, the hashes of dyld-cache-probe, iokitd-patched and SystemVersion.plist, and the signature
#    of the Big Sur trees (ui, core, finder-icons). The Data forwarders, FileCoordination plist and FinderTest derive from
#    the stock Darling files at assembly time. Same stamp: the prefix is reused untouched. Different stamp: a new prefix is
#    built in a temporary directory beside the target and swapped in with `mv -T`, then the old one is removed; a live
#    prefix is never changed in place, and the swap is refused while a Sugarplum session runs (session/windowserver.pid).
#    A prefix without a stamp is refused.
#  - Overlay files (SkyLight, SkyLightStock, crash tracer, metadata probe, libsystem_eligibility; the finder layer uses
#    the Finder variant; the apple-skylight and finder layers add the readback library), declared once in
#    aqua_prefix_overlays. They are not in the stamp. Every aqua_prefix_ensure compares each one with the staged copy and
#    refreshes those that differ (temporary name, rename), so a SkyLight rebuild never rebuilds a prefix and no runner can
#    run a stale one. The refresh is refused while a session runs.
# Per-run state (logs, LaunchServices database, caches) is in neither. The runners still install SkyLight, the daemons
# and shims on every launch.
# Run directly: sugarplum-vm-prefix.sh check|ensure LAYER PREFIX (check exits 0 ok, 3 missing, 4 stale, 5 unstamped).
# The stock dyld mtime must not change while assembling. Callers may set work and stage; they default to ~/sugarplum-work.
# shellcheck disable=SC2154

AQUA_PREFIX_VERSION=2
work=${work:-$HOME/sugarplum-work}
stage=${stage:-$work/stage}
aqua_prefix_self=$(readlink -f "${BASH_SOURCE[0]}")
aqua_prefix_boot=$stage/bootstrap
aqua_prefix_probe=$stage/dist/experiments/big-sur-cache
aqua_prefix_stock_root=${SUGARPLUM_HARNESS_DARLING_ROOT:-/usr/local/libexec/darling}
aqua_prefix_finder_sha=5d7d0db44dbe733892220377c67e7417ba4b918abde4d347433a0f24badd1e82
aqua_prefix_dock_sha=daefa8a250c97dbf4e08e0d36a66b67a82669f811a639ad65608b3159f3cc3bd

aqua_prefix_log() { printf 'prefix: %s\n' "$*" >&2; }
aqua_prefix_die() { aqua_prefix_log "ERROR: $*"; return 1; }

# Fresh Darling init into the empty directory $1: first boot, host certificate import, shutdown.
aqua_prefix_init() (
    set -e
    local copy=$1 stock=$aqua_prefix_stock_root/usr/lib/dyld before after anchors i
    export DPREFIX=$copy
    before=$(stat -c %y "$stock")
    trap 'timeout -k 2 10 darling shutdown </dev/null || true' EXIT
    timeout -k 3 30 darling shell uname -a </dev/null
    # Host certificate import continues after the first shell returns.
    # An early shutdown can strand certsIndex.data.<pid> on the next boot.
    anchors=$copy/System/Library/Security/Certificates.bundle/Contents/Resources
    for ((i=0; i<100; i++)); do
        if [[ -s $anchors/certsIndex.data && -s $anchors/certsTable.data && -s $copy/Library/Keychains/System.keychain ]]; then break; fi
        sleep .2
    done
    test -s "$anchors/certsIndex.data" && test -s "$anchors/certsTable.data" || {
        echo 'Darling host certificate import did not finish' >&2
        exit 1
    }
    timeout -k 2 10 darling shutdown </dev/null
    trap - EXIT
    after=$(stat -c %y "$stock")
    echo "Initialized $copy stock dyld before=$before after=$after"
    [[ $before == "$after" ]]
)

# Frameworks that got a Versions/X/Resources directory need Versions/Current -> X and Resources -> Versions/Current/Resources.
aqua_prefix_link_frameworks() {
    local prefix=$1 dir fw version
    while IFS= read -r dir; do
        version=${dir%/Resources}
        version=${version##*/}
        fw=${dir%/Resources}
        fw=${fw%/*}
        [[ ${fw##*/} == Versions ]] || continue
        fw=${fw%/*}
        [[ $fw == *.framework ]] || continue
        if [[ ! -e $fw/Versions/Current && ! -L $fw/Versions/Current ]]; then ln -s "$version" "$fw/Versions/Current"; fi
        if [[ ! -e $fw/Resources && ! -L $fw/Resources ]]; then ln -s Versions/Current/Resources "$fw/Resources"; fi
    done < <(find "$prefix/System/Library" -type d -path '*.framework/Versions/*/Resources' 2>/dev/null)
}

# System/Volumes/Data forwarders to the merged Darling root (the Finder needs them).
aqua_prefix_data_volume() {
    local prefix=$1 data=$1/System/Volumes/Data directory name target link
    local entries=()
    for directory in "$prefix" "$prefix/System" "$prefix/System/Volumes" "$data"; do
        if [[ -L $directory || ( -e $directory && ! -d $directory ) ]]; then
            echo "Unexpected Finder prefix path: $directory" >&2
            return 1
        fi
    done
    for name in Applications Developer Library Network System Users Volumes bin cores dev etc home opt private proc sbin tmp usr var; do
        if [[ ! -e $prefix/$name && ! -L $prefix/$name && ! -e $aqua_prefix_stock_root/$name && ! -L $aqua_prefix_stock_root/$name ]]; then
            continue
        fi
        target=../../../$name
        link=$data/$name
        if [[ -L $link && $(readlink -- "$link") == "$target" ]]; then
            continue
        fi
        if [[ -e $link || -L $link ]]; then
            echo "Unexpected existing Finder Data entry: $link" >&2
            return 1
        fi
        entries+=("$name")
    done
    # The upper directory masks Darling's lower Data symlink. Resolve each
    # forwarder from inside the mounted Darling root to include both layers.
    (umask 022; mkdir -p -- "$data")
    for name in "${entries[@]}"; do
        ln -sT -- "../../../$name" "$data/$name"
    done
}

# The stock com.apple.FileCoordination.plist without MachServices.com.apple.ProgressReporting.
aqua_prefix_progress_plist() {
    /usr/bin/python3 - "$aqua_prefix_stock_root" "$1" <<'PY'
import os
from pathlib import Path
import plistlib
import sys
import tempfile

stock_root, prefix = map(Path, sys.argv[1:])
path = Path("System/Library/LaunchDaemons/com.apple.FileCoordination.plist")
destination = prefix / path
service = "com.apple.ProgressReporting"

def load_plist(file):
    with file.open("rb") as stream:
        return plistlib.load(stream)

for parent in (prefix, prefix / "System", prefix / "System/Library", destination.parent):
    if parent.is_symlink() or (parent.exists() and not parent.is_dir()):
        sys.exit(f"Unexpected Finder prefix path: {parent}")

expected = load_plist(stock_root / path)
services = expected.get("MachServices")
if not isinstance(services, dict) or services.get(service) is not True:
    sys.exit(f"Expected enabled {service} in the stock file coordination plist")
del services[service]
expected_bytes = plistlib.dumps(expected)

if not os.path.lexists(destination):
    os.umask(0o022)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=destination.parent) as staged:
        staged.write(expected_bytes)
        staged.flush()
        os.fchmod(staged.fileno(), 0o644)
        try:
            os.link(staged.name, destination)
        except FileExistsError:
            pass  # A concurrent install must pass the same verification.

if destination.is_symlink() or not destination.is_file():
    sys.exit(f"Unexpected Finder file coordination path: {destination}")
if plistlib.dumps(load_plist(destination)) != expected_bytes:
    sys.exit(f"Conflicting Finder file coordination plist: {destination}")
print(f"Finder file coordination plist verified: omitted only MachServices.{service}")
PY
}

aqua_prefix_layer_base() {
    local p=$1 boot=$aqua_prefix_boot
    cp -a "$boot/ui/." "$p/"
    aqua_prefix_link_frameworks "$p"
    install -D -m 0644 "$boot/overlays/System/Library/CoreServices/SystemVersion.plist" "$p/System/Library/CoreServices/SystemVersion.plist"
    install -D -m 0755 "$aqua_prefix_probe/dyld-cache-probe" "$p/usr/lib/dyld"
    install -D -m 0755 "$stage/iokitd-patched" "$p/usr/sbin/iokitd"
}

aqua_prefix_layer_finder() {
    local p=$1 boot=$aqua_prefix_boot core=$1/System/Library/CoreServices folder
    aqua_prefix_layer_base "$p"
    mkdir -p "$core"
    cp -a "$boot/core/Finder.app" "$boot/core/Dock.app" "$core/"
    echo "$aqua_prefix_finder_sha  $core/Finder.app/Contents/MacOS/Finder" | sha256sum -c - >&2
    echo "$aqua_prefix_dock_sha  $core/Dock.app/Contents/MacOS/Dock" | sha256sum -c - >&2
    cp -a "$boot/finder-icons/." "$p/"
    aqua_prefix_link_frameworks "$p"
    local f
    for f in PrivateFrameworks/IconFoundation PrivateFrameworks/IconServices; do
        test -s "$p/System/Library/$f.framework/Resources/Info.plist"
    done
    test -s "$p/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/GenericFolderIcon.icns"
    for f in CoreGlyphs CoreGlyphsPrivate; do
        test -n "$(find "$p/System/Library/CoreServices/$f.bundle" -name Assets.car -type f -size +0c -print)"
    done
    aqua_prefix_data_volume "$p"
    aqua_prefix_progress_plist "$p" >&2
    folder=$p/Users/$(id -un)/FinderTest
    mkdir -p "$folder/Subfolder"
    touch "$folder"/{Alpha,Bravo}.txt
}

# Where SkyLight resolves in LAYER's prefix after assembly. The base and finder layers install the Rust overlay and
# Darling's stock SkyLight as SkyLightStock. The apple-skylight layer installs neither: the path is then Darling's own
# stock SkyLight, seen through the prefix from the Darling root, which is what processes that load SkyLight from disk
# (launchservicesd, through CoreGraphics) get; apps in that mode list Apple's SkyLight from the cache.
# aqua_prefix_skylight_expect PREFIX checks it for an apple-skylight prefix: no file of ours at the path, the stock one
# present.
aqua_prefix_skylight_expect() {
    local prefix=$1 sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/SkyLight
    if [[ -e $prefix/$sky || -e $prefix/${sky}Stock ]]; then
        aqua_prefix_die "an apple-skylight prefix has our SkyLight overlay ($prefix/$sky): it must not"
        return 1
    fi
    [[ -e $aqua_prefix_stock_root/$sky ]] || { aqua_prefix_die "Darling's stock SkyLight is missing at $aqua_prefix_stock_root/$sky"; return 1; }
}

# The apple-skylight layer is the base layer; its difference is the overlay list below.
aqua_prefix_layer_apple_skylight() { aqua_prefix_layer_base "$@"; }

aqua_prefix_inputs() {
    case $1 in
        base | apple-skylight) echo ui ;;
        finder) echo ui core finder-icons ;;
        *) return 1 ;;
    esac
}

# The stamp text for LAYER (see the header).
aqua_prefix_stamp() {
    local layer=$1 input sig archive
    archive=$(awk '{print $1; exit}' "$work"/bootstrap/*.tar.zst.sha256 2>/dev/null || true)
    printf 'layer=%s version=%s\n' "$layer" "$AQUA_PREFIX_VERSION"
    printf 'assembler %s\n' "$(sha256sum "$aqua_prefix_self" | cut -d' ' -f1)"
    printf 'darling-archive %s\n' "${archive:-none}"
    printf 'dyld-cache-probe %s\n' "$(sha256sum "$aqua_prefix_probe/dyld-cache-probe" | cut -d' ' -f1)"
    printf 'iokitd-patched %s\n' "$(sha256sum "$stage/iokitd-patched" | cut -d' ' -f1)"
    printf 'SystemVersion.plist %s\n' "$(sha256sum "$aqua_prefix_boot/overlays/System/Library/CoreServices/SystemVersion.plist" | cut -d' ' -f1)"
    for input in $(aqua_prefix_inputs "$layer"); do
        sig=$aqua_prefix_boot/$input.sig
        [[ -s $sig ]] || { aqua_prefix_die "missing $sig; run harness/vm/vm-bootstrap.sh on the Mac to stage the Big Sur media"; return 1; }
        printf '%s %s\n' "$input" "$(cat "$sig")"
    done
}

# The overlay files of LAYER as "staged source|path in the prefix|mode". The only list; build and sync both use it.
aqua_prefix_overlays() {
    local sky=System/Library/PrivateFrameworks/SkyLight.framework/Versions/A o=$aqua_prefix_boot/overlays
    local eligibility=$o/usr/lib/system/libsystem_eligibility.dylib
    if [[ $1 == finder ]]; then eligibility=$aqua_prefix_boot/finder-overlay/libsystem_eligibility.dylib; fi
    if [[ $1 != apple-skylight ]]; then
        printf '%s|%s|%s\n' "$o/$sky/SkyLight" "$sky/SkyLight" 0755 "$o/$sky/SkyLightStock" "$sky/SkyLightStock" 0755
    fi
    if [[ $1 == apple-skylight || $1 == finder ]]; then
        # The libraries that apps on Apple's SkyLight run with: readback (crates/layer-readback) for pixels and preference
        # access (overlays/src/preference_access.c) for the keyboard layout. The apple-skylight layer still has nothing at
        # SkyLight's path. The finder layer has them for Finder, beside our SkyLight overlay for Dock.
        printf '%s|%s|%s\n' \
            "$o/usr/lib/libsugarplum-layer-readback.dylib" usr/lib/libsugarplum-layer-readback.dylib 0755 \
            "$o/usr/lib/libsugarplum-preference-access.dylib" usr/lib/libsugarplum-preference-access.dylib 0755
    fi
    printf '%s|%s|%s\n' \
        "$o/usr/lib/libdarling_crash_trace.dylib" usr/lib/libdarling_crash_trace.dylib 0755 \
        "$o/usr/lib/libaqua-app-metadata-test.dylib" usr/lib/libaqua-app-metadata-test.dylib 0755 \
        "$eligibility" usr/lib/system/libsystem_eligibility.dylib 0755
}

# Install the overlay files of LAYER that differ from the staged ones (temporary name, then rename). With "nobusy" the
# session check is skipped (a prefix under assembly).
aqua_prefix_sync_overlays() {
    local layer=$1 p=$2 mode=${3:-} src dest m entry todo=()
    while IFS='|' read -r src dest m; do
        [[ -s $src ]] || { aqua_prefix_die "staged overlay $src is missing; run harness/vm/vm-bootstrap.sh"; return 1; }
        cmp -s "$src" "$p/$dest" 2>/dev/null || todo+=("$src|$dest|$m")
    done < <(aqua_prefix_overlays "$layer")
    if ((${#todo[@]} == 0)); then return 0; fi
    if [[ $mode != nobusy ]] && aqua_prefix_busy; then
        aqua_prefix_die "overlay files in $p differ from the staged ones but a Sugarplum session is running; log out, then run again."
        return 1
    fi
    for entry in "${todo[@]}"; do
        IFS='|' read -r src dest m <<<"$entry"
        install -D -m "$m" "$src" "$p/$dest.new.$$"
        mv -f "$p/$dest.new.$$" "$p/$dest"
        aqua_prefix_log "refreshed $dest in $p"
    done
}

aqua_prefix_build_layer() {
    local layer=$1 copy=$2 stamp=$3
    umask 022
    aqua_prefix_init "$copy" >&2
    local fn=aqua_prefix_layer_${layer//-/_}
    "$fn" "$copy"
    aqua_prefix_sync_overlays "$layer" "$copy" nobusy
    printf '%s\n' "$stamp" > "$copy/.sugarplum-prefix"
}

aqua_prefix_assemble() {
    local layer=$1 prefix=$2 stamp copy stock before after
    stamp=$(aqua_prefix_stamp "$layer") || return 1
    stock=$aqua_prefix_stock_root/usr/lib/dyld
    before=$(stat -c %y "$stock")
    [[ -s $aqua_prefix_probe/dyld-cache-probe && -s $stage/iokitd-patched ]] \
        || { aqua_prefix_die "dyld-cache-probe or iokitd-patched is not staged; run harness/vm/vm-bootstrap.sh"; return 1; }
    aqua_prefix_log "assembling $prefix (layer $layer)"
    copy=$(mktemp -d "$prefix.XXXXXX")
    # The build runs in its own bash so that errexit stays active inside the layer functions.
    if ! work=$work stage=$stage bash "${BASH_SOURCE[0]}" build-layer "$layer" "$copy" "$stamp"; then
        DPREFIX=$copy timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true
        [[ $copy == "$prefix".?????? ]] && rm -rf "$copy"
        aqua_prefix_die "could not assemble $prefix"
        return 1
    fi
    after=$(stat -c %y "$stock")
    if [[ $before != "$after" ]]; then
        aqua_prefix_die "stock dyld mtime changed during assembly: before=$before after=$after"
        return 1
    fi
    if [[ -e $prefix ]]; then
        # A stale prefix with our stamp: move it aside, then drop it once the new one is in place.
        mv -T "$prefix" "$copy.old"
        mv -T "$copy" "$prefix"
        rm -rf "$copy.old"
    else
        mv -T "$copy" "$prefix"
    fi
    aqua_prefix_log "assembled $prefix"
}

# True while a Sugarplum session (SDDM or harness) owns the compositor.
aqua_prefix_busy() {
    local pid
    pid=$(cat "$work/session/windowserver.pid" 2>/dev/null) || return 1
    kill -0 "$pid" 2>/dev/null
}

# Prints ok, missing, stale or unstamped and returns 0, 3, 4 or 5.
aqua_prefix_status() {
    local layer=$1 prefix=$2 want
    [[ $prefix == "$work"/prefix-* && ! -L $prefix ]] || { aqua_prefix_die "refusing prefix path $prefix"; return 1; }
    aqua_prefix_inputs "$layer" >/dev/null || { aqua_prefix_die "unknown layer $layer"; return 1; }
    want=$(aqua_prefix_stamp "$layer") || return 1
    if [[ ! -e $prefix ]]; then echo missing; return 3; fi
    if [[ ! -f $prefix/.sugarplum-prefix ]]; then echo unstamped; return 5; fi
    if [[ $(cat "$prefix/.sugarplum-prefix") == "$want" ]]; then echo ok; return 0; fi
    echo stale
    return 4
}

aqua_prefix_ensure_stamp() {
    local layer=$1 prefix=$2 state rc=0
    state=$(aqua_prefix_status "$layer" "$prefix") || rc=$?
    case $state in
        ok) return 0 ;;
        missing) ;;
        unstamped)
            aqua_prefix_die "$prefix has no .sugarplum-prefix stamp, so it was not assembled by sugarplum-vm-prefix.sh; I will not touch it. Move or delete it (stop its darling first) and run again."
            return 1 ;;
        stale)
            if aqua_prefix_busy; then
                aqua_prefix_die "$prefix is stale (assembler or Big Sur inputs changed) but a Sugarplum session is running; log out, then run again."
                return 1
            fi
            aqua_prefix_log "$prefix is stale (assembler or Big Sur inputs changed); rebuilding it beside the old one"
            DPREFIX=$prefix timeout -k 2 10 darling shutdown </dev/null >/dev/null 2>&1 || true ;;
        *) return "${rc:-1}" ;;
    esac
    aqua_prefix_assemble "$layer" "$prefix"
}

aqua_prefix_ensure() {
    aqua_prefix_ensure_stamp "$1" "$2" && aqua_prefix_sync_overlays "$1" "$2"
}

# Run directly: check|ensure LAYER PREFIX, and build-layer LAYER COPY STAMP (used by aqua_prefix_assemble).
if [[ ${BASH_SOURCE[0]} == "$0" ]]; then
    set -Eeuo pipefail
    case ${1:-} in
        build-layer) aqua_prefix_build_layer "$2" "$3" "$4" ;;
        check) aqua_prefix_status "$2" "$3" || exit $? ;;
        ensure) aqua_prefix_ensure "$2" "$3" ;;
        *) echo "Usage: $0 check|ensure LAYER PREFIX (the runners source this file)" >&2; exit 2 ;;
    esac
fi
