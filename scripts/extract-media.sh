#!/usr/bin/env bash
# extract-media.sh - extract the files sugarplum needs from the user's own
# Big Sur InstallAssistant.pkg into a folder that is never committed.
# Runs on Debian 13 x86_64 (primary) and macOS (secondary).
set -Eeuo pipefail

if (( BASH_VERSINFO[0] < 4 )); then
  echo "ERROR: bash 4+ required (this is ${BASH_VERSION}). On macOS use Homebrew bash: brew install bash" >&2
  exit 1
fi

IPSW_VERSION="3.1.750"
IPSW_DEB_URL="https://github.com/blacktop/ipsw/releases/download/v${IPSW_VERSION}/ipsw_${IPSW_VERSION}_linux_x86_64.deb"
IPSW_DEB_SHA256="708d7f9a0a3948cee59f80cbf33fad00a3d48de2bd691308cdca97ff1faee61c"

# sha256|label|build
KNOWN_MEDIA=(
  "ee6cbf2707337e05bdacef36bc3052945d1b28393174dc6d53be633f8cc3dcc4|macOS Big Sur 11.7.11 (20G1443)|20G1443"
)

DEFAULT_APP_REGEX='^System/(Applications/Calculator\.app|Library/CoreServices/launchservicesd$|Library/CoreServices/(Finder|Dock|SystemUIServer|ControlCenter)\.app|Library/PrivateFrameworks/SkyLight\.framework/Versions/A/Resources/WindowServer$)'
DYLD_RANGE='payload\.00[34]$'

# The binaries that must exist (relative to the OTA root).
MAIN_BINARIES=(
  System/Library/CoreServices/launchservicesd
  System/Applications/Calculator.app/Contents/MacOS/Calculator
  System/Library/CoreServices/Finder.app/Contents/MacOS/Finder
  System/Library/CoreServices/Dock.app/Contents/MacOS/Dock
  System/Library/CoreServices/SystemUIServer.app/Contents/MacOS/SystemUIServer
  System/Library/CoreServices/ControlCenter.app/Contents/MacOS/ControlCenter
  System/Library/PrivateFrameworks/SkyLight.framework/Versions/A/Resources/WindowServer
)
MAIN_BUNDLES=(
  System/Applications/Calculator.app
  System/Library/CoreServices/Finder.app
  System/Library/CoreServices/Dock.app
  System/Library/CoreServices/SystemUIServer.app
  System/Library/CoreServices/ControlCenter.app
  System/Library/PrivateFrameworks/SkyLight.framework
)

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(dirname "$SCRIPT_DIR")"

MEDIA=""
OTA_ZIP=""
OUT="$REPO_DIR/media"
EXTRA_PATTERNS=()
WITH_X86_64H=0
KEEP_ZIP=0
SKIP_SHA=0
FORCE=0
INSTALL_DEPS=0
ORIG_ARGS=("$@")

OS="$(uname -s)"
SZ=""
WORK=""          # <out>/.tmp
MNT=""
MOUNTED=0
ZIP=""           # OTA zip path in use
PLIST_XML=""     # SharedSupport xml, if available
MEDIA_SHA="n/a"
MEDIA_MATCH="n/a"
KNOWN_BUILD=""
OS_VERSION=""
BUILD=""
FINAL=""
IPSW_VER_ACTUAL=""

log()  { printf '[%s] %s\n' "$(date +%H:%M:%S)" "$*"; }
warn() { printf '[%s] WARNING: %s\n' "$(date +%H:%M:%S)" "$*" >&2; }
die()  { printf '[%s] ERROR: %s\n' "$(date +%H:%M:%S)" "$*" >&2; exit 1; }

# shellcheck disable=SC2329  # invoked via trap
on_err() {
  printf 'ERROR: command failed (exit %s) at line %s: %s\n' "$1" "$2" "$3" >&2
}
trap 'on_err "$?" "$LINENO" "$BASH_COMMAND"' ERR

# shellcheck disable=SC2329  # invoked via trap
cleanup() {
  local rc=$?
  trap - ERR
  set +e
  if [[ "$MOUNTED" -eq 1 && -n "$MNT" ]]; then
    for _ in 1 2 3; do
      hdiutil detach "$MNT" >/dev/null 2>&1 && { MOUNTED=0; break; }
      sleep 2
    done
    if [[ "$MOUNTED" -eq 1 ]]; then
      hdiutil detach -force "$MNT" >/dev/null 2>&1 && MOUNTED=0
    fi
    [[ "$MOUNTED" -eq 0 ]] || echo "WARNING: could not detach $MNT" >&2
  fi
  if [[ -n "$MNT" && "$MOUNTED" -eq 0 && -d "$MNT" ]]; then
    rmdir "$MNT" 2>/dev/null
  fi
  if [[ -n "$WORK" && -d "$WORK" && "$MOUNTED" -eq 0 ]]; then
    rm -rf "$WORK"
  fi
  exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

usage() {
  cat <<USAGE
Usage: ${0##*/} (--media PKG | --ota-zip ZIP) [options]

Extract the dyld shared cache and the Big Sur shell binaries from your own
InstallAssistant.pkg into a folder that must never be committed.

  --media PKG           Big Sur InstallAssistant.pkg
  --ota-zip ZIP         An already-extracted OTA zip (skips the pkg/dmg stage)
  --out DIR             Output directory (default: <repo>/media)
  --extra-pattern RE    Extra path regex to extract (repeatable, OR-ed)
  --with-x86_64h        Also extract dyld_shared_cache_x86_64h
  --keep-zip            Linux: keep the OTA zip at <out>/cache/<build>.ota.zip
  --skip-sha            Do not hash the pkg / identify known media
  --force               Overwrite an existing <out>/<build>/; accept non-20G builds
  --install-deps        Linux only: apt-get install 7zip file and ipsw v${IPSW_VERSION}
  -h, --help            Show this help

Disk: needs 30 GB free on Linux (peak about 25 GB plus output), 18 GB on macOS.
Result: <out>/<build>/{dyld/,root/,manifest.txt}
USAGE
}

need_arg() { [[ $# -ge 2 && -n "${2:-}" ]] || die "option $1 needs a value"; }

parse_args() {
  while [[ $# -gt 0 ]]; do
    case "$1" in
      --media)         need_arg "$@"; MEDIA="$2"; shift 2 ;;
      --ota-zip)       need_arg "$@"; OTA_ZIP="$2"; shift 2 ;;
      --out)           need_arg "$@"; OUT="$2"; shift 2 ;;
      --extra-pattern) need_arg "$@"; EXTRA_PATTERNS+=("$2"); shift 2 ;;
      --with-x86_64h)  WITH_X86_64H=1; shift ;;
      --keep-zip)      KEEP_ZIP=1; shift ;;
      --skip-sha)      SKIP_SHA=1; shift ;;
      --force)         FORCE=1; shift ;;
      --install-deps)  INSTALL_DEPS=1; shift ;;
      -h|--help)       usage; exit 0 ;;
      *) usage >&2; die "unknown option: $1" ;;
    esac
  done
  if [[ -n "$MEDIA" && -n "$OTA_ZIP" ]] || [[ -z "$MEDIA" && -z "$OTA_ZIP" ]]; then
    usage >&2
    die "exactly one of --media or --ota-zip is required"
  fi
  [[ -z "$MEDIA" || -f "$MEDIA" ]] || die "not a file: $MEDIA"
  [[ -z "$OTA_ZIP" || -f "$OTA_ZIP" ]] || die "not a file: $OTA_ZIP"
  case "$OS" in Linux|Darwin) ;; *) die "unsupported OS: $OS" ;; esac
  if [[ "$INSTALL_DEPS" -eq 1 && "$OS" != Linux ]]; then
    die "--install-deps is Linux only"
  fi
}

# ---------------------------------------------------------------- helpers
sha256_of() {
  if [[ "$OS" == Darwin ]]; then shasum -a 256 "$1" | awk '{print $1}'
  else sha256sum "$1" | awk '{print $1}'; fi
}
size_of() {
  # A GNU stat (nix coreutils) can come first in PATH on macOS; use Apple's.
  if [[ "$OS" == Darwin ]]; then /usr/bin/stat -f %z "$1"; else stat -c %s "$1"; fi
}
free_kb() { df -Pk "$1" | awk 'NR==2 {print $4}'; }

abs_path() { # existing file -> absolute path
  local d b
  d="$(cd "$(dirname "$1")" && pwd)"; b="$(basename "$1")"
  printf '%s/%s' "$d" "$b"
}

# ---------------------------------------------------------------- deps
install_deps() {
  [[ "$INSTALL_DEPS" -eq 1 ]] || return 0
  log "installing dependencies (sudo)"
  sudo apt-get install -y 7zip file
  local d deb
  d="$(mktemp -d)"
  deb="$d/ipsw_${IPSW_VERSION}_linux_x86_64.deb"
  curl -fL --retry 3 -o "$deb" "$IPSW_DEB_URL"
  if [[ "$(sha256sum "$deb" | awk '{print $1}')" != "$IPSW_DEB_SHA256" ]]; then
    rm -rf "$d"
    die "sha256 mismatch for downloaded ipsw .deb"
  fi
  sudo apt-get install -y "$deb"
  rm -rf "$d"
}

# ---------------------------------------------------------------- preflight
preflight() {
  command -v ipsw >/dev/null 2>&1 || die "ipsw not found (v$IPSW_VERSION). Linux: re-run with --install-deps. macOS: brew install blacktop/tap/ipsw"
  IPSW_VER_ACTUAL="$(ipsw version 2>/dev/null | sed -n 's/^Version: *\([^,]*\).*/\1/p' | head -n1 || true)"
  if [[ "$IPSW_VER_ACTUAL" != "$IPSW_VERSION" ]]; then
    warn "ipsw version is '${IPSW_VER_ACTUAL:-unknown}', pinned is $IPSW_VERSION"
  fi

  local need_gb
  if [[ "$OS" == Linux ]]; then
    if command -v 7zz >/dev/null 2>&1; then SZ=7zz
    elif command -v 7z >/dev/null 2>&1; then SZ=7z
    elif [[ -n "$OTA_ZIP" ]]; then :
    else die "7-Zip not found (7zz or 7z); use --install-deps"; fi
    command -v file >/dev/null 2>&1 || die "'file' not found; use --install-deps"
    need_gb=30
  else
    command -v lipo >/dev/null 2>&1 || die "lipo not found"
    if [[ -n "$MEDIA" ]]; then
      command -v xar >/dev/null 2>&1 || die "xar not found"
      command -v hdiutil >/dev/null 2>&1 || die "hdiutil not found"
      command -v pkgutil >/dev/null 2>&1 || die "pkgutil not found"
    fi
    need_gb=18
  fi
  [[ -z "$OTA_ZIP" ]] || need_gb=8

  mkdir -p "$OUT"
  OUT="$(cd "$OUT" && pwd)"
  local kb
  kb="$(free_kb "$OUT")"
  if [[ "$kb" -lt $((need_gb*1024*1024)) ]]; then
    die "free disk in $OUT is $((kb/1024/1024)) GiB, need >= ${need_gb} GiB"
  fi
  log "preflight OK: OS=$OS ipsw=${IPSW_VER_ACTUAL:-?} free=$((kb/1024/1024))GiB out=$OUT"
}

make_work() {
  WORK="$OUT/.tmp"
  rm -rf "$WORK"
  mkdir -p "$WORK/ipswtmp"
  export TMPDIR="$WORK/ipswtmp"
}

# ---------------------------------------------------------------- identify
identify_media() {
  [[ -n "$MEDIA" ]] || return 0
  MEDIA="$(abs_path "$MEDIA")"
  if [[ "$OS" == Darwin ]]; then
    log "checking pkg signature"
    if ! pkgutil --check-signature "$MEDIA" 2>&1 | grep -q 'signed Apple Software'; then
      die "pkgutil does not report 'signed Apple Software' for $MEDIA"
    fi
  fi
  if [[ "$SKIP_SHA" -eq 1 ]]; then
    MEDIA_SHA="skipped"
    MEDIA_MATCH="skipped"
    return 0
  fi
  log "hashing $MEDIA (this takes a while)"
  MEDIA_SHA="$(sha256_of "$MEDIA")"
  local e sha label build
  MEDIA_MATCH="unknown media (not in KNOWN_MEDIA)"
  for e in "${KNOWN_MEDIA[@]}"; do
    IFS='|' read -r sha label build <<<"$e"
    if [[ "$sha" == "$MEDIA_SHA" ]]; then
      MEDIA_MATCH="known: $label"
      KNOWN_BUILD="$build"
    fi
  done
  log "sha256: $MEDIA_SHA ($MEDIA_MATCH)"
  [[ -n "$KNOWN_BUILD" ]] || warn "unknown media; continuing"
  check_existing_output "$KNOWN_BUILD"
}

check_existing_output() {
  local b="$1"
  [[ -n "$b" && -e "$OUT/$b" ]] || return 0
  if [[ "$FORCE" -eq 1 ]]; then
    warn "$OUT/$b exists and will be overwritten (--force)"
  else
    die "$OUT/$b already exists; use --force to overwrite"
  fi
}

# ---------------------------------------------------------------- get zip
get_zip_darwin() {
  log "extracting SharedSupport.dmg from the pkg (xar)"
  xar -xf "$MEDIA" -C "$WORK" SharedSupport.dmg 2>&1 | grep -v -e DEPRECATION -e 'no longer under active' -e 'Clients of xar' -e '^$' || true
  [[ -f "$WORK/SharedSupport.dmg" ]] || die "xar did not produce SharedSupport.dmg"
  # Mount point lives in /tmp: hdiutil gets "Permission denied" for mount points
  # under some user folders (TCC-protected dirs / other volumes).
  MNT="$(mktemp -d /tmp/sugarplum-mnt.XXXXXX)"
  log "mounting SharedSupport.dmg read-only"
  hdiutil attach -readonly -nobrowse -noverify -mountpoint "$MNT" "$WORK/SharedSupport.dmg" >/dev/null
  MOUNTED=1
  local z=("$MNT"/com_apple_MobileAsset_MacSoftwareUpdate/*.zip)
  [[ -f "${z[0]}" ]] || die "no OTA zip under com_apple_MobileAsset_MacSoftwareUpdate/ in the dmg"
  ZIP="${z[0]}"
  [[ ! -f "$MNT/com_apple_MobileAsset_MacSoftwareUpdate.xml" ]] || PLIST_XML="$MNT/com_apple_MobileAsset_MacSoftwareUpdate.xml"
  log "OTA zip (in place): $ZIP"
}

get_zip_linux() {
  local fail_hint="Try the macOS path (extract on a Mac and copy <out>/<build>/ here), or pass --ota-zip with an OTA zip obtained elsewhere."
  local dmg="$WORK/SharedSupport.dmg" listing
  log "extracting SharedSupport.dmg from the pkg (7-Zip)"
  "$SZ" x -txar -y "-o$WORK" "$MEDIA" SharedSupport.dmg >"$WORK/7z-pkg.log" 2>&1 \
    || { cat "$WORK/7z-pkg.log" >&2; die "7-Zip could not extract SharedSupport.dmg from the pkg. $fail_hint"; }
  [[ -f "$dmg" ]] || die "SharedSupport.dmg missing after 7-Zip extraction. $fail_hint"

  listing="$WORK/dmg-listing.txt"
  "$SZ" l -slt "$dmg" >"$listing" 2>&1 || true
  log "7-Zip listing of SharedSupport.dmg:"
  sed 's/^/    /' "$listing"

  # records after the '----------' line: pick *.hfs, else largest Size
  local entry
  entry="$(awk '
    /^----------$/ {on=1; next}
    !on {next}
    /^Path = / {p=substr($0,8)}
    /^Size = / {s=substr($0,8)}
    /^$/ { if (p!="") {print s "\t" p}; p=""; s="" }
    END { if (p!="") print s "\t" p }
  ' "$listing" | awk -F'\t' '
    $2 ~ /\.hfs$/ {print $2; found=1; exit}
    {if ($1+0 > max) {max=$1+0; best=$2}}
    END { if (!found && best!="") print best }
  ')"
  [[ -n "$entry" ]] || die "could not find an HFS partition in the dmg listing (see log above). $fail_hint"
  log "HFS entry: $entry"

  "$SZ" x -y "-o$WORK/hfs" "$dmg" "$entry" >"$WORK/7z-hfs.log" 2>&1 \
    || { cat "$WORK/7z-hfs.log" >&2; die "7-Zip failed to extract the HFS partition. $fail_hint"; }
  rm -f "$dmg"
  local hfs
  hfs="$(find "$WORK/hfs" -type f | head -n1)"
  [[ -n "$hfs" ]] || die "HFS image not found after extraction. $fail_hint"

  "$SZ" x -y -r "-o$WORK/zip" "$hfs" \
      'com_apple_MobileAsset_MacSoftwareUpdate/*.zip' 'com_apple_MobileAsset_MacSoftwareUpdate.xml' \
      >"$WORK/7z-zip.log" 2>&1 \
    || { cat "$WORK/7z-zip.log" >&2; die "7-Zip failed to extract the OTA zip from the HFS image. $fail_hint"; }
  rm -rf "$WORK/hfs"
  ZIP="$(find "$WORK/zip" -type f -name '*.zip' | head -n1)"
  [[ -n "$ZIP" ]] || { "$SZ" l "$hfs" 2>/dev/null | head -50; die "OTA zip not found inside the HFS image. $fail_hint"; }
  PLIST_XML="$(find "$WORK/zip" -type f -name 'com_apple_MobileAsset_MacSoftwareUpdate.xml' | head -n1)"
  log "OTA zip: $ZIP"
}

get_zip() {
  if [[ -n "$OTA_ZIP" ]]; then
    ZIP="$(abs_path "$OTA_ZIP")"
    return 0
  fi
  if [[ "$OS" == Darwin ]]; then get_zip_darwin; else get_zip_linux; fi
}

# ---------------------------------------------------------------- version
plist_value() { # file key -> value, searching recursively
  python3 -I -c '
import plistlib, sys
def find(o, k):
    if isinstance(o, dict):
        if k in o and not isinstance(o[k], (dict, list)):
            return str(o[k])
        for v in o.values():
            r = find(v, k)
            if r: return r
    elif isinstance(o, list):
        for v in o:
            r = find(v, k)
            if r: return r
    return ""
with open(sys.argv[1], "rb") as f:
    print(find(plistlib.load(f), sys.argv[2]))
' "$1" "$2"
}

detect_version() {
  log "reading OTA metadata"
  local info
  info="$(ipsw ota info "$ZIP" 2>&1)" || { echo "$info" >&2; die "ipsw ota info failed"; }
  OS_VERSION="$(sed -n 's/^[[:space:]]*Version[[:space:]]*=[[:space:]]*//p' <<<"$info" | head -n1 | sed 's/[[:space:]]*$//')"
  BUILD="$(sed -n 's/^[[:space:]]*BuildVersion[[:space:]]*=[[:space:]]*//p' <<<"$info" | head -n1 | sed 's/[[:space:]]*$//')"
  [[ -n "$OS_VERSION" && -n "$BUILD" ]] || { echo "$info" >&2; die "could not parse Version/BuildVersion from ipsw ota info"; }
  log "OTA: version $OS_VERSION build $BUILD"
  if [[ "$BUILD" != 20G* ]]; then
    if [[ "$FORCE" -eq 1 ]]; then warn "build $BUILD is not Big Sur (20G*); continuing (--force)"
    else die "build $BUILD is not Big Sur 11.x (20G*); use --force to override"; fi
  fi

  if [[ -n "$PLIST_XML" ]] && command -v python3 >/dev/null 2>&1; then
    local pv pb
    pv="$(plist_value "$PLIST_XML" OSVersion 2>/dev/null || true)"
    pb="$(plist_value "$PLIST_XML" Build 2>/dev/null || true)"
    if [[ -n "$pv" && -n "$pb" ]]; then
      if [[ "$pv" == "$OS_VERSION" && "$pb" == "$BUILD" ]]; then
        log "dmg plist cross-check OK ($pv / $pb)"
      else
        die "dmg plist says $pv / $pb but OTA says $OS_VERSION / $BUILD"
      fi
    else
      warn "could not read OSVersion/Build from the dmg plist; skipped cross-check"
    fi
  fi

  check_existing_output "$BUILD"

  if [[ "$KEEP_ZIP" -eq 1 ]]; then
    if [[ "$OS" == Linux && -z "$OTA_ZIP" ]]; then
      mkdir -p "$OUT/cache"
      mv "$ZIP" "$OUT/cache/$BUILD.ota.zip"
      ZIP="$OUT/cache/$BUILD.ota.zip"
      log "kept OTA zip: $ZIP"
    else
      warn "--keep-zip only applies to the Linux pkg path; ignored"
    fi
  fi
}

# ---------------------------------------------------------------- extract
build_regex() {
  local r="($DEFAULT_APP_REGEX)" x
  for x in "${EXTRA_PATTERNS[@]+"${EXTRA_PATTERNS[@]}"}"; do
    r+="|($x)"
  done
  printf '%s' "$r"
}

extract_dyld() {
  local stage="$WORK/$BUILD/dyld-stage" archs=(--dyld-arch x86_64) found
  [[ "$WITH_X86_64H" -eq 0 ]] || archs+=(--dyld-arch x86_64h)
  mkdir -p "$stage"
  log "extracting dyld shared cache (ranged search)"
  ipsw ota extract "$ZIP" --dyld "${archs[@]}" --confirm --json --range "$DYLD_RANGE" --output "$stage" \
    >"$WORK/ipsw-dyld.json" 2>"$WORK/ipsw-dyld.err" || true
  found="$(find "$stage" -type f -name dyld_shared_cache_x86_64 | head -n1)"
  if [[ -z "$found" ]]; then
    warn "ranged search found nothing; falling back to a full search"
    ipsw ota extract "$ZIP" --dyld "${archs[@]}" --confirm --json --output "$stage" \
      >"$WORK/ipsw-dyld.json" 2>"$WORK/ipsw-dyld.err" \
      || { cat "$WORK/ipsw-dyld.err" >&2; die "ipsw dyld extraction failed"; }
  fi
}

extract_apps() {
  local stage="$WORK/$BUILD/apps-stage"
  mkdir -p "$stage"
  log "extracting shell binaries and bundles"
  ipsw ota extract "$ZIP" --pattern "$(build_regex)" --confirm --output "$stage" \
    >"$WORK/ipsw-apps.log" 2>&1 \
    || { tail -n 30 "$WORK/ipsw-apps.log" >&2; die "ipsw app extraction failed"; }
}

assemble() {
  local dstage="$WORK/$BUILD/dyld-stage" astage="$WORK/$BUILD/apps-stage"
  local asm="$WORK/$BUILD/final" f root
  mkdir -p "$asm/dyld"
  while IFS= read -r f; do
    mv "$f" "$asm/dyld/$(basename "$f")"
  done < <(find "$dstage" -type f -name 'dyld_shared_cache_*' ! -name '*.map' ! -name '*.json')
  root="$(find "$astage" -maxdepth 1 -type d -name '*__MacOS' | head -n1)"
  [[ -n "$root" ]] || root="$(find "$astage" -mindepth 1 -maxdepth 1 -type d | head -n1)"
  [[ -n "$root" && -d "$root/System" ]] || die "no System/ tree found in the app extraction output ($astage)"
  mv "$root" "$asm/root"
  FINAL="$OUT/$BUILD"
  if [[ -e "$FINAL" ]]; then
    [[ "$FORCE" -eq 1 ]] || die "$FINAL already exists; use --force to overwrite"
    rm -rf "$FINAL"
  fi
  mv "$asm" "$FINAL"
  # ipsw writes every file 0644; restore the executable bit of the Mach-O binaries.
  python3 -I "$REPO_DIR/harness/tools/normalize-media-modes.py" "$FINAL/root"
}

# ---------------------------------------------------------------- verify
archs_of() {
  if [[ "$OS" == Darwin ]]; then lipo -archs "$1" 2>/dev/null || true
  else file -b "$1" 2>/dev/null || true; fi
}

verify() {
  log "verifying"
  local bad=0 c hdr f archs b
  for c in dyld_shared_cache_x86_64 $([[ "$WITH_X86_64H" -eq 1 ]] && echo dyld_shared_cache_x86_64h); do
    f="$FINAL/dyld/$c"
    if [[ ! -f "$f" ]]; then echo "MISSING: $f" >&2; bad=1; continue; fi
    hdr="$(head -c 16 "$f" | tr -d '\0')"
    if [[ "$hdr" == dyld_v1* && "$hdr" == *x86_64* ]]; then
      log "  $c header OK: '$hdr'"
    else
      echo "BAD HEADER in $f: '$hdr'" >&2; bad=1
    fi
  done
  for b in "${MAIN_BINARIES[@]}"; do
    f="$FINAL/root/$b"
    if [[ ! -f "$f" ]]; then echo "MISSING: $b" >&2; bad=1; continue; fi
    archs="$(archs_of "$f")"
    if [[ "$archs" == *x86_64* ]]; then log "  ok ($(echo "$archs" | head -c 60)): $b"
    else echo "NO x86_64 in $b: '$archs'" >&2; bad=1; fi
  done
  [[ "$bad" -eq 0 ]] || die "verification failed"
}

# ---------------------------------------------------------------- manifest
write_manifest() {
  local m="$FINAL/manifest.txt" f b n
  {
    echo "sugarplum media manifest"
    echo "date: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "host: $OS $(uname -m) $(uname -r)"
    echo "args: ${ORIG_ARGS[*]+"${ORIG_ARGS[*]}"}"
    echo "media: ${MEDIA:-<none; --ota-zip $ZIP>}"
    echo "media sha256: $MEDIA_SHA"
    echo "media identification: $MEDIA_MATCH"
    echo "OSVersion: $OS_VERSION"
    echo "Build: $BUILD"
    echo "ipsw version: ${IPSW_VER_ACTUAL:-unknown}"
    echo
    echo "# sha256  size  path"
    for f in "$FINAL"/dyld/*; do
      echo "$(sha256_of "$f")  $(size_of "$f")  dyld/$(basename "$f")"
    done
    for b in "${MAIN_BINARIES[@]}"; do
      echo "$(sha256_of "$FINAL/root/$b")  $(size_of "$FINAL/root/$b")  root/$b"
    done
    echo
    echo "# files per bundle"
    for b in "${MAIN_BUNDLES[@]}"; do
      n="$(find "$FINAL/root/$b" -type f 2>/dev/null | wc -l | tr -d ' ')"
      echo "$n  root/$b"
    done
    echo "$(find "$FINAL/root" -type f | wc -l | tr -d ' ')  total files under root/"
  } >"$m"
}

summary() {
  echo
  echo "=== Summary ==="
  echo "Output: $FINAL"
  du -sh "$FINAL" "$FINAL"/dyld "$FINAL"/root 2>/dev/null || true
  echo "Manifest: $FINAL/manifest.txt"
  echo
  echo "Next step: if extracted on macOS, copy $FINAL/ to the Debian machine. Never commit it."
}

main() {
  parse_args "$@"
  install_deps
  preflight
  make_work
  identify_media
  get_zip
  detect_version
  extract_dyld
  extract_apps
  assemble
  verify
  write_manifest
  summary
}

main "$@"
