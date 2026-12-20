#!/usr/bin/env bash
# Sourced helper (macOS): turns the user's own Big Sur installer into the OTA zip that `ipsw ota` reads.
#   source harness/tools/ota-source.sh
#   ota_source_open [INSTALLER]   sets OTA_ZIP; mounts and unpacks only what is needed
#   ota_source_close              detaches every mount and removes the temporary files (idempotent)
# INSTALLER (or SUGARPLUM_HARNESS_INSTALLER, default <repo>/InstallAssistant.pkg) may be
#   - InstallAssistant.pkg                         (xar -> SharedSupport.dmg -> mount)
#   - a createinstallmedia image (.iso/.dmg/.cdr)   (mount -> Install macOS*.app/.../SharedSupport.dmg -> mount)
#   - SharedSupport.dmg                            (mount)
#   - an "Install macOS*.app" folder or a mounted SharedSupport volume
#   - the OTA zip itself
# SUGARPLUM_HARNESS_OTA_ZIP names an already-open zip and skips all mounting (extract-bootstrap-media.sh sets it
# so its children share one mount). The build is checked with `ipsw ota info` and must be 20G1443.
# The first ota_source_open installs `trap ota_source_close EXIT` when the shell has no EXIT trap; callers with their
# own trap call ota_source_close from it. Compatible with bash 3.2.

OTA_EXPECTED_BUILD=20G1443
OTA_ZIP=
OTA_MOUNTS=()
OTA_TMP=
OTA_LAST_MNT=
OTA_LAST_DMG=
OTA_REPO=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)

ota_log() { printf '[ota-source] %s\n' "$*" >&2; }
ota_die() { printf '[ota-source] ERROR: %s\n' "$*" >&2; return 1; }

# Attach IMAGE read-only; the mount point is left in OTA_LAST_MNT. It lives in /private/tmp because hdiutil gets
# "Permission denied" for mount points under some user folders.
ota_attach() {
    local mnt
    mnt=$(mktemp -d /private/tmp/sugarplum-ota.XXXXXX) || return 1
    if ! hdiutil attach -readonly -nobrowse -noverify -mountpoint "$mnt" "$1" >/dev/null; then
        rmdir "$mnt"
        ota_die "hdiutil could not attach $1"
        return 1
    fi
    OTA_MOUNTS+=("$mnt")
    OTA_LAST_MNT=$mnt
    ota_log "mounted $(basename "$1") at $mnt"
}

# Find the OTA zip under a SharedSupport volume; sets OTA_ZIP.
ota_find_zip() {
    local z
    for z in "$1"/com_apple_MobileAsset_MacSoftwareUpdate/*.zip; do
        if [[ -f $z ]]; then OTA_ZIP=$z; return 0; fi
    done
    return 1
}

# Find Install macOS*.app/Contents/SharedSupport/SharedSupport.dmg under DIR (the volume or the app itself).
ota_find_shared_support() {
    local d
    for d in "$1"/Install*.app/Contents/SharedSupport/SharedSupport.dmg "$1"/Contents/SharedSupport/SharedSupport.dmg; do
        if [[ -f $d ]]; then OTA_LAST_DMG=$d; return 0; fi
    done
    return 1
}

# Resolve a mounted volume or app folder to the zip.
ota_resolve_dir() {
    ota_find_zip "$1" && return 0
    if ota_find_shared_support "$1"; then
        ota_attach "$OTA_LAST_DMG" || return 1
        ota_find_zip "$OTA_LAST_MNT" && return 0
    fi
    ota_die "no OTA zip (com_apple_MobileAsset_MacSoftwareUpdate/*.zip) found under $1"
}

ota_source_open() {
    local input=${1:-${SUGARPLUM_HARNESS_INSTALLER:-$OTA_REPO/InstallAssistant.pkg}} info
    if [[ -z $(trap -p EXIT) ]]; then trap ota_source_close EXIT; fi
    if [[ -n ${SUGARPLUM_HARNESS_OTA_ZIP:-} ]]; then
        [[ -f $SUGARPLUM_HARNESS_OTA_ZIP ]] || { ota_die "SUGARPLUM_HARNESS_OTA_ZIP is not a file: $SUGARPLUM_HARNESS_OTA_ZIP"; return 1; }
        OTA_ZIP=$SUGARPLUM_HARNESS_OTA_ZIP
    else
        [[ -e $input ]] || { ota_die "installer not found: $input (pass a path or set SUGARPLUM_HARNESS_INSTALLER)"; return 1; }
        command -v ipsw >/dev/null || { ota_die 'ipsw not found (nix develop, or brew install blacktop/tap/ipsw)'; return 1; }
        input=$(cd "$(dirname "$input")" && pwd)/$(basename "$input")
        ota_log "installer: $input"
        local base=${SUGARPLUM_HARNESS_TMPDIR:-$OTA_REPO/media}
        case $input in
            *.zip) OTA_ZIP=$input ;;
            *.pkg)
                command -v xar >/dev/null || { ota_die 'xar not found'; return 1; }
                mkdir -p "$base"
                OTA_TMP=$(mktemp -d "$base/.ota-source.XXXXXX") || return 1
                ota_log 'extracting SharedSupport.dmg from the pkg (xar)'
                xar -xf "$input" -C "$OTA_TMP" SharedSupport.dmg 2>&1 | grep -v -e DEPRECATION -e 'no longer under active' -e 'Clients of xar' -e '^$' >&2 || true
                [[ -f $OTA_TMP/SharedSupport.dmg ]] || { ota_die 'xar did not produce SharedSupport.dmg'; return 1; }
                ota_attach "$OTA_TMP/SharedSupport.dmg" || return 1
                ota_resolve_dir "$OTA_LAST_MNT" || return 1 ;;
            *)
                if [[ -d $input ]]; then
                    ota_resolve_dir "$input" || return 1
                else
                    ota_attach "$input" || return 1
                    ota_resolve_dir "$OTA_LAST_MNT" || return 1
                fi ;;
        esac
    fi
    info=$(ipsw ota info "$OTA_ZIP" 2>&1) || { printf '%s\n' "$info" >&2; ota_die "ipsw ota info failed for $OTA_ZIP"; return 1; }
    if [[ $info != *$OTA_EXPECTED_BUILD* ]]; then
        ota_die "expected Big Sur $OTA_EXPECTED_BUILD in $OTA_ZIP (the installer is a different build)"
        return 1
    fi
    ota_log "OTA zip: $OTA_ZIP (build $OTA_EXPECTED_BUILD)"
}

ota_source_close() {
    local rc=$? i mnt left=0
    set +e
    for ((i = ${#OTA_MOUNTS[@]} - 1; i >= 0; i--)); do
        mnt=${OTA_MOUNTS[i]}
        for _ in 1 2 3; do
            hdiutil detach "$mnt" >/dev/null 2>&1 && break
            sleep 2
        done
        if ota_is_mounted "$mnt"; then hdiutil detach -force "$mnt" >/dev/null 2>&1; fi
        if ota_is_mounted "$mnt"; then
            ota_log "WARNING: could not detach $mnt"
            left=1
        else
            rmdir "$mnt" 2>/dev/null
        fi
    done
    OTA_MOUNTS=()
    if [[ -n $OTA_TMP && $left -eq 0 ]]; then rm -rf "$OTA_TMP"; fi
    OTA_TMP=
    return "$rc"
}

ota_is_mounted() { mount | grep -qF " on $1 ("; }
